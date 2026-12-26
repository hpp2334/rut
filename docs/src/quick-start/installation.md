# Installation

rut reaches your project in two ways, ranked by intent:

1. **Depend on the engine crates** from your own Rust project through a
   Cargo git dependency. This is the intended path — your `Cargo.toml`
   names this repository and a commit, and the engine (lexer, parser,
   compiler, typed bytecode, VM) builds as part of *your* build, ready
   to [embed](../reference/embedding.md).
2. **Build the `rut` CLI** from a checkout of this repository — the
   **temporary-run** lane: running module directories and bundles,
   `fmt`, `dump`, `pack`. The fastest way to poke at the language; not
   the way anyone ships.

Both lanes build the same engine, and the crates are not published to
crates.io — the git dependency is the only consumption path.

## Use rut in your project

### Prerequisites

- **Rust (nightly)** — the repo pins an exact nightly in
  `rust-toolchain.toml` (because `rut-vm-threaded` uses incomplete
  features); `rustup` installs it on the first build. Any recent
  `rustup` works.
- **git** — to fetch the dependency.

- **Node.js 20+** — only if you want to build or drive the wasm
  playground (the rest of the book does not need it).

No checkout of this repository is needed — your `Cargo.toml` does
everything.

### Depend on the crates

Name the engine crates as git dependencies:

```toml
[dependencies]
rut-driver = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-vm     = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-ast    = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
```

Grab the current commit and drop it into every `rev`:

```sh
git ls-remote https://github.com/hpp2334/rut.git HEAD
```

Pin **all** the rut crates to the **same** rev — cargo then resolves
them to a single checkout, one consistent engine. These three are the
minimal embedder set for the smoke below: the run chain, the parser's
`Mode`, and the VM itself — the compile verifies, the VM decodes (the
driver pulls `rut-ir` and the rest transitively). Add `rut-native`
the same way when the program walks in from a directory — it is the
filesystem/wire half
([embedding and native modules](../reference/embedding.md)).

### Pin the nightly

`rut-vm` depends on `rut-vm-threaded`, which uses the incomplete
`#![feature(explicit_tail_calls)]` and
`#![feature(rust_preserve_none_cc)]` — a stable toolchain refuses to
build it. Give your project the same pin the repo uses (check this
repo's `rust-toolchain.toml` for the current value):

```toml
# your project's rust-toolchain.toml
[toolchain]
channel = "nightly-2026-07-15"
```

### Smoke-test the embed

One rut module — compiled, verified, booted, called from Rust — the
[embedding loop](../reference/embedding.md) at minimum size:

```rust
use rut_driver::{BundleBuilder, Session};
use rut_vm::interp::{HostRegistry, Limits, Vm};

const SRC: &str = "offer function answer() -> i32 { return 6 * 7; }";

fn main() -> Result<(), String> {
    // 1. compile the module — the builtin surface is offered
    let compiled = Session::builder()
        .bundle(BundleBuilder::module("app", SRC, rut_ast::parser::Mode::Impl).build())
        .build()
        .compile()
        .map_err(|e| e.msg)?;
    if !compiled.graph.diags.is_empty() {
        for d in &compiled.graph.diags {
            eprintln!("error: {}", d.msg);
        }
        std::process::exit(1);
    }
    // 2. boot the VM — `Limits::default()` is uncapped
    let mut vm = Vm::new_from_compiled(compiled)
        .map_err(|e| e.msg)?
        .limits(Limits::default())
        .hosts(HostRegistry::new())
        .build()
        .map_err(|e| e.msg)?;
    // 3. call an export, get a Rust value back
    let answer: i32 = vm.call::<_, i32>("answer", ()).map_err(|t| t.msg)?;
    println!("{answer}");
    Ok(())
}
```

`offer function` is the host-callable surface — what `vm.call` can name.
`cargo run` prints `42`: a rut value crossed into Rust unchanged, no
extra host bindings involved.

When the program uses a package with host rows (`ink`, `http`), add
its crate the same way (`rut-ink`, `rut-http`) and fold its
`pkg()` through `.package(..)`. A pure-rut package (`json`, `flow`,
`sse`) needs no crate — its `deps` row in the project's `rut.jsonc`
is the whole mount. The [embedding and native
modules](../reference/embedding.md) page is
the full contract.

## The rut CLI — temporary runs

For temporary runs the repo builds a standalone binary — three ways to
get it on `PATH`, pick one.

### `cargo install` from git — no checkout

```sh
rustup toolchain install nightly-2026-07-15
cargo +nightly-2026-07-15 install --git https://github.com/hpp2334/rut.git --locked rut-cli
```

The pinned nightly is not optional — the engine builds on incomplete
features (see [Pin the nightly](#pin-the-nightly) above) and a stable
toolchain refuses to; the pin is `nightly-2026-07-15` (check this
repo's `rust-toolchain.toml` for the current value). `--locked` builds
against the repo's committed `Cargo.lock`. The binary lands at
`~/.cargo/bin/rut`, normally already on `PATH`.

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

All three lanes end in the same `rut` binary — call it by path or put
it on your `PATH` (the pages here use the bare name). `rut --help`
prints the surface (and `rut <command> --help` each command's flags):

```sh
rut --help
```

```text
the rut toolchain's temporary-run lane: run, scaffold, install, format, pack, inspect

Usage: rut <COMMAND>

Commands:
  run      compile and run a package directory or a packed archive (`.rutbundle`)
  new      scaffold a hello-world module directory (the five packages as deps)
  install  resolve the url deps and pin them in rut.lock
  fmt      the source formatter — canonical house layout, rewrite in place
  pack     pack a package directory into a deterministic `.rutbundle` archive
  dump     the AST + IR readbacks for one file
  help     Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

The binary embeds the whole engine: lexer, parser, compiler, typed
bytecode, and the VM. The engine surface is `builtin` (mounted into
every program); the repo's packages (`ink`, `json`,
`http`, …) ship as source zips on jsDelivr —
source compiles with YOUR toolchain, so a pinned zip never goes stale
the way compiled IR can. A program says `import { Logger } from "ink";` and its
manifest's `deps` row
mounts the package from the CDN, pinned by the project's `rut.lock`
([dependency kinds](../reference/dependency-kinds.md)), since every rut
program is a module directory ([your first rut
program](first-program.md)).

Try it:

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

`rut install` fetched `ink` from jsDelivr into the **global dep store**
(`$RUT_HOME/deps` — `~/.rut` by default, one content-addressed dir per
pinned dep, shared by every project; nothing lands inside `hello/` —
the project stays `rut.jsonc` + `rut.lock` + `src/`, and runs mount the
store's extracted trees directly) and pinned its sha256 in
`hello/rut.lock` — the lock every later load verifies against,
committed alongside the manifest (same manifest + same `rut.lock` ⇒
identical resolved world). `rut install --locked` re-verifies the pair
without writing, re-warming the store on a miss (the CI lane).

The hand-typed walkthrough is the lesson — the manifest is what you
are learning. When it is routine, `rut new hello` is the one-step
equivalent: it scaffolds the directory in three files (`rut.jsonc`
plus the matching `rut.lock` plus the hello `src/index.rut`), with the
five repo packages as url deps and the pins already in the lock
([the rut CLI](../reference/cli.md)).

If that printed, the CLI is ready. Continue to
[your first rut program](first-program.md) — and keep the lane's role
in mind: the CLI is for **temporary runs** (`run`, `fmt`,
`dump`, `pack`), not a shipping path. Real projects depend on the
crates and embed the engine; [the rut CLI](../reference/cli.md) is the
binary's reference.

## Optional: the wasm playground

The [playground](playground.md) runs the same engine compiled to
WebAssembly. Building it needs [wasm-pack](https://rustwasm.github.io/wasm-pack/)
and one extra target:

```sh
rustup target add wasm32-unknown-unknown
wasm-pack build crates/rut-wasm --target web --release
wasm-pack build crates/rut-lsp-wasm --target web --release
# the JS face + declarations the editors import (pkg/index.js, pkg/index.d.ts)
node crates/rut-lsp-wasm/scripts/build-lsp-pkg.mjs
```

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
