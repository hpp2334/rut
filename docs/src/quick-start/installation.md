# Installation

rut reaches your project in two ways, ranked by intent:

1. **Depend on the engine crates** from your own Rust project through a
   Cargo git dependency. This is the intended path — your `Cargo.toml`
   names this repository and a commit, and the engine (frontend,
   compiler, structured core-wasm backend, runtime, host layer, and the
   wasmtime/wasmi engines) builds as part of *your* build, ready to
   [embed](../reference/embedding.md).
2. **Build the `rut` CLI** from a checkout of this repository — the
   **temporary-run** lane: running package directories and source zips,
   `fmt`, `dump`, `pack`, `publish`, `new`, `install`.
   The fastest way to poke at the language; not the way anyone ships.

Both lanes build the same engine, and the crates are not published to
crates.io — the git dependency is the only consumption path.

## Use rut in your project

### Prerequisites

- **Rust stable `1.100.0`** — the repo pins it in `rust-toolchain.toml`
  (`channel = "1.100.0"`). There is no nightly requirement: nightly is
  not needed by any crate.
- **git** — to fetch the dependency.
- **Node.js 20+** — only if you want to build or drive the wasm
  playground, the book's ▶ Run buttons, or the browser e2e lane (the
  rest of the book does not need it).
- The **`wasm32-unknown-unknown`** target (and **`wasm32-wasip3`** for
  WASI 0.3 component provider artifacts) only when building wasm faces or
  provider artifacts.

Tool preflight for a repo checkout — one script installs and verifies
the pin:

```sh
scripts/preflight-toolchains.sh
```

It verifies (installing when missing) the active stable `1.100.0`
toolchain, the `wasm32-unknown-unknown` and `wasm32-wasip3` targets for
it, and the exact locked helper crates the runtime/provider wasm build
lane uses (`wat = "=1.240.0"`, `wasmparser = "=0.240.0"`,
`wasm-encoder = "=0.240.0"` in `Cargo.lock`). There is **no
`wasm-tools` CLI** dependency: WAT assembly, validation and the runtime
artifact transform use the pinned crates, and the exact flags live in
`scripts/wasm-flags.env`. Preview1 is not a provider target.

### Depend on the crates

Name the engine crates as git dependencies:

```toml
[dependencies]
rut-driver   = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-native   = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-host     = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-wasmtime = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-ast      = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
```

Grab the current commit and drop it into every `rev`:

```sh
git ls-remote https://github.com/hpp2334/rut.git HEAD
```

Pin **all** the rut crates to the **same** rev — cargo then resolves
them to a single checkout, one consistent engine. These five are the
minimal native embedder set: the run chain (`rut-driver`), the
filesystem/wire half (`rut-native`), the host boundary (`rut-host`), the
wasmtime engine (`rut-wasmtime`), and the frontend (`rut-ast`, used
only if you author provider rows with `rut-provider`). Add
`rut-provider` when you write your own provider crate, and
`rut-wasmi` when you embed the browser-side engine natively.

### Smoke-test the embed

One rut module — compiled to core wasm, converted to `EngineInput`,
booted in the wasmtime engine, and called from Rust — the
[embedding loop](../reference/embedding.md) at minimum size:

```rust
use rut_host::{HostEngine, Limits, ProviderPolicy};
use rut_wasmtime::Engine;

const SRC: &str = "offer function answer() -> i32 { return 6 * 7; }";

fn main() -> Result<(), String> {
    // 1. compose and compile the module — the builtin surface is offered
    let program = rut_driver::BundleBuilder::module("app", SRC).build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .map_err(|e| e.to_string())?;
    if !compiled.diags().is_empty() {
        eprint!("{}", compiled.render_diags());
        std::process::exit(1);
    }
    // 2. convert to the engine-neutral input and boot the native engine
    let mut engine = Engine::builder(compiled.into_engine_input().map_err(|e| e.to_string())?)
        .provider_policy(ProviderPolicy::new())
        .limits(Limits {
            fuel: 0,
            cancel_fuel: 1_000_000,
            heap_limit_bytes: None,
        })
        .build()
        .map_err(|t| t.message)?;
    // 3. call an offer, get a Rust value back
    let answer: i32 = engine.call_offer("answer", ()).map_err(|t| t.message)?;
    println!("{answer}");
    Ok(())
}
```

`offer function` is the host-callable surface — what `call_offer` can
name. `cargo run` prints `42`: a rut value crossed into Rust unchanged,
no extra host bindings involved.

When the program uses a package with host rows (`ink`, `http`), add the
package to the manifest. Provider artifacts are committed inside the
package directory under `host/<channel>/…`; the portable providers are
WASI 0.3 components (`kind: "wasi"`, target `wasm32-wasip3`) and use
`ProviderPolicy::new()`'s default `wasi:cli`/`wasi:clocks`/`wasi:random`/
`wasi:http` grants (filesystem needs an explicit preopen or grant;
sockets need an explicit grant). A `native` provider is a trusted-host
exception and must be allowlisted by exact package `Spec` hash and
artifact sha256 through `ProviderPolicy::allow_native` (or the CLI's
`--allow-native-provider <package>`), and `{ "kind": "rust", "abi": 1 }`
rows are supplied in-process by the embedding binary. A pure-rut package
(`flow`, `json`, `sse`) needs no provider artifact and no crate — its
`deps` row is the whole mount. The [embedding and native
modules](../reference/embedding.md) and [providers](../reference/providers.md)
pages are the full contract.

## The rut CLI — temporary runs

For temporary runs the repo builds a standalone binary — three ways to
get it on `PATH`, pick one. All build on stable `1.100.0`.

### `cargo install` from git — no checkout

```sh
cargo install --git https://github.com/hpp2334/rut.git --locked rut-cli
```

`--locked` builds against the repo's committed `Cargo.lock`. The
binary lands at `~/.cargo/bin/rut`, normally already on `PATH`.

### `cargo install` from a checkout

```sh
git clone https://github.com/hpp2334/rut.git
cd rut
cargo install --path crates/rut-cli --locked
```

Standing inside the clone, rustup resolves the repo's
`rust-toolchain.toml` pin for you — same binary, same destination.

### Plain build

```sh
git clone https://github.com/hpp2334/rut.git
cd rut
cargo build --release -p rut-cli
export PATH="$PWD/target/release:$PATH"
```

Provider packages carry their committed artifacts in the tree; they are
rebuilt with plain cargo using the pinned `1.100.0` toolchain, the flags
in `scripts/wasm-flags.env`, and the recipes in [building provider
artifacts with cargo](../reference/providers.md#building-provider-artifacts-with-cargo):
`RUT_PROVIDER_WASIP3_RUSTFLAGS cargo build --release --locked --target
wasm32-wasip3` for `wasi` components, `RUT_PROVIDER_RUSTFLAGS cargo
build --release --locked --target wasm32-unknown-unknown` for `web-wasm`
core modules, and the host-triple cdylib recipe for `native`. The release
workflow `.github/workflows/publish-package.yml` performs these direct
cargo builds for the released package, copies each artifact to its
declared `host/<channel>/…` path, verifies native artifacts in the pinned
container from `scripts/provider-builder.env`, and asserts `git diff
--exit-code -- "$pkg/host" provider.lock.json` before publishing. The
fixture lane's direct-cargo check is
`scripts/build-fixture-providers.sh --check`. Commit any rebuilt bytes.

All three lanes end in the same `rut` binary — call it by path or put
it on your `PATH` (the pages here use the bare name). `rut --help`
prints the surface (and `rut <command> --help` each command's flags):

```sh
rut --help
```

```text
the rut toolchain's temporary-run lane: run, scaffold, install, publish, format, pack, inspect

Usage: rut <COMMAND>

Commands:
  run      compile and run a package directory or a packed source zip (`.zip`)
  new      scaffold a hello-world module directory (the five packages as deps)
  install  resolve the url deps and pin them in rut.lock
  publish  publish one package version to the registries (reads RUT_OIDC_TOKEN)
  fmt      the source formatter — canonical house layout, rewrite in place
  pack     pack a package directory into a deterministic source zip (`<dir>.zip`)
  dump     the AST + IR readbacks for one file
  help     Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

The binary embeds the whole engine: frontend, compiler, core-wasm
backend, runtime artifact, host layer, and the native wasmtime engine.
The engine surface is `builtin` (mounted into every program); the
repo's packages (`ink`, `json`, `http`, …) ship as source zips —
source compiles with YOUR toolchain, so a pinned zip never goes stale
the way compiled IR can. A program says `import { Logger } from "ink";`
and its manifest's `deps` row mounts the package from the registry (or
a direct url / local path), pinned by the project's `rut.lock`
([dependency kinds](../reference/dependency-kinds.md)), since every rut
program is a module directory ([your first rut
program](first-program.md)).

Try it — from a checkout, a local `path` row needs no registry:

```sh
mkdir -p hello/src
cat > hello/rut.jsonc <<'EOF'
// hello/rut.jsonc — the manifest IS the program's door
{
  "name": "hello",
  "deps": {
    // from a repo checkout: point at the local package directory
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

A project that consumes published releases instead declares the
manifest's `"registry": "https://registry.example"` and
`"ink": { "version": "0.2.0" }` rows; `rut install hello` resolves the
versions, verifies metadata digests, and pins the source zips in
`hello/rut.lock`. `rut run` and `rut pack` never download: every url
and registry dep must already sit in the global dep store
(`$RUT_HOME/deps`, `~/.rut` by default), and `rut install --locked`
re-verifies the lock without writing or fetching an unpinned URL
(an unreadable or malformed lock refuses loudly naming the lock path).
From a checkout,
`crates/rut-cli/template/` carries the scaffold `rut new hello` writes:
the five repo packages as per-package registry `version` rows
(`0.2.0`, version-lockstep with the workspace), a canonical placeholder
registry origin substituted by the release/bake, and the lock-v2 pins
([the rut CLI](../reference/cli.md)).

## Optional: the wasm playground

The [playground](playground.md) runs the same engine compiled to
WebAssembly. Building it needs [wasm-pack](https://rustwasm.github.io/wasm-pack/)
and the `wasm32-unknown-unknown` target:

```sh
rustup target add wasm32-unknown-unknown
wasm-pack build crates/rut-wasm --target web --release
wasm-pack build crates/rut-lsp-wasm --target web --release
# the JS face + declarations the editors import (pkg/index.js, pkg/index.d.ts)
node crates/rut-lsp-wasm/scripts/build-lsp-pkg.mjs
```

`rut-wasm` is the outer wasm-bindgen module: it embeds the compiler,
driver, host layer, the `rut-wasmi` engine, the committed
`rut_runtime.wasm` artifact, and the fixed package zips. The demo/book
stage only the outer module (`rut.wasm` + its glue) — runtime bytes and
fixed package zips are embedded inside
([the browser wasm engine](../reference/browser.md)).

or, from `demo/`, the one-command lane that also copies the artifacts
into place:

```sh
cd demo && npm install && npm run build:wasm
```

## Optional: build this book

The documentation is an [mdbook](https://rust-lang.github.io/mdBook/)
site:

```sh
cargo install mdbook --locked
mdbook serve docs     # live-reload preview at http://localhost:3000
mdbook build docs     # static site in docs/book/
```

The book's ▶ Run buttons ride `docs/wasm/rut.wasm` + `rut-wasm.js`
(built by `node scripts/deploy.cjs --book`); `node scripts/deploy.cjs
--book --dry-run` runs the full book build and staging without
uploading.
