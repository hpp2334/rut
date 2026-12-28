# The rut CLI

The `rut` binary is the toolchain's command-line face. It is also a
**full native host**: running a program walks its directory, compiles
the whole closure to structured core wasm, selects/binds manifest-
declared external provider artifacts under policy, boots the native
wasmtime engine, and drives the async loop — the same contract an
embedded host implements ([embedding and native modules](embedding.md)).
The CLI has no Rust host-provider registration door: a program whose
demands are covered only by a `{ "kind": "rust", "abi": 1 }` package
fails at boot with the missing-registration error naming the package,
`Spec`, and row count; run it from a Rust embedder registering
`rust_provider`/`rust_provider_for` ([host functions](host-fns.md)).

It is the **temporary-run** lane: running package directories and their
packed source zips, `fmt`, `dump`, `pack`, `new`, `install`, `publish`,
and `provider build`. The intended consumption path is depending on the
engine crates from your own project through a Cargo git dependency
([installation](../quick-start/installation.md)) and embedding the
engine ([embedding and native modules](embedding.md)) — this page
documents the binary itself. To get the binary: `cargo install` from
git (stable `1.100.0`), `cargo install --path` from a checkout, or a
plain `cargo build --release` ([installation](../quick-start/installation.md)).

```sh
rut run [<dir | package.zip>] [--offer <function>] [--fuel N]
        [--allow-native-provider <package>]
rut new <dir>
rut install [<dir>] [--locked]
rut publish <dir> --registry <origin> [--tag <name>@v<version>]
rut fmt <file.rut | dir> [--check]
rut pack <dir> [-o out]
rut provider build [--check] [--workspace] [--root <dir>] [<package-dir>...]
rut dump <file.rut>
```

The arg surface is clap: `rut --help` prints the commands, `rut
<command> --help` the flags. `run` and `install` take their `<dir>`
optionally — omitted, both act on the working directory (`.`): inside
a module directory, `rut run` runs it and `rut install` pins it.
Running `rut` with no subcommand prints the help to stderr and exits 2;
a parse error — an unknown flag, a dangling flag value, an unparsable
`--fuel` — is the same exit 2 with clap's message.

## `run`

Compiles and executes. Two input forms — every rut program is a module
directory ([project structure](project-structure.md)), so there is no
loose-file shape:

| input | pipeline |
|---|---|
| `dir` (a module directory with `rut.jsonc`) | the walk packs the whole closure into a source zip in memory, `Bundle::parse` stages it as source pkgs, the run chain compiles the whole closure to one guest core-wasm module + metadata, converts to `EngineInput`, boots `rut-wasmtime`, and drives the designated offer. There is no run cache: every run compiles the sources it was given |
| `mod.zip` (a packed source zip) | the same contract packed: the bytes parse straight into the program value, no cache lane ([source packages and the source zip](source-zip.md)) |

The **install-first law**: `run` and `pack` never download. Before the
walk, every url/registry dep the closure declares must already sit in
the global dep store — a missing set is one aggregated refusal (exit 2)
naming each dep and the fix: ``run: 1 url dep not in the global dep
store — run `rut install` first:`` (one `spec — url` line per dep).
[`install`](#install) is the only downloading lane; everything after
the gate — the walk, the mount door's pin check, the compile, the drive
— reads the store only, cache-only and hermetic.

A loose `.rut` file is refused at the door (exit 2) — give the directory
a `rut.jsonc` naming the package, or run its packed source zip.

Flags and defaults:

| item | behavior |
|---|---|
| `--offer <function>` | name the `offer function` to run. Without the flag: exactly one `offer function` runs the program; several refuse to guess (exit 1, naming the set); none reports `no `offer function` — nothing to run (declare one: `offer function main() { .. }`)`. A named function that is not an offer function is a loud error |
| `--fuel N` | cap the checkpoint budget for the top-level invocation/session. Fuel is opt-in: without the flag the run is uncapped (`0`); a missing or unparsable value is exit 2. A positive count is **checkpoint units** (compiler-inserted function-entry/loop ticks plus runtime loop checkpoints), not an op count; exhaustion is a terminal `OutOfFuel` trap + ordered reset |
| `--allow-native-provider <package>` | allowlist one package's declared `native` provider target; repeatable, one package per occurrence. Resolves the exact `(package, Spec hash, artifact sha256)` from the compiled bundle and adds a `ProviderPolicy::allow_native` entry. Packages with no declared native target refuse; `wasi` 0.3 component providers need no flag (default grants cover `wasi:cli`/`wasi:clocks`/`wasi:random`/`wasi:http`; `wasi:filesystem` needs an embedder preopen/grant and `wasi:sockets` an explicit grant — the CLI exposes no grant flags) |
| heap limit | fixed at 64 MiB, charged at every runtime allocation; exceeding it is a terminal `OutOfMemory` reset |
| interrupts | no interrupt lane and no interrupt knob: a runaway program is bounded by the opt-in fuel budget, never preempted |

Providers bound by `run`: the program's own manifest-declared external
provider artifacts. `ink`'s `wasi` component logger and `http`'s `wasi`
component transport (`wasi:http`) are part of the packages' zips and run
under the default component grants — no native allowlist is needed for
either; `--allow-native-provider <package>` is only for a package that
declares a trusted-host `native` target (the CLI does not auto-allow
native providers — default-deny policy). A `kind: "rust"` manifest declaration
has no artifact and no CLI registration flag: `rut run` fails boot with
the missing-registration error (`missing rust provider registration for
package ... spec ... (row count ...)`) and directs the program to a Rust
embedder with `rust_provider`/`rust_provider_for`
([embedding and native modules](embedding.md)). The program's own
sources come from its manifest.

Execution: the **designated offer function** is called once with no
arguments; an offer function that declares parameters or a non-`nil`
return is accepted for arguments `[]` (a parameter/shape trap surfaces
at the boundary). There is no `main` convention: the offer function's
name is whatever it declares, and without `--offer` exactly one `offer
function` must exist. Then the async driving loop runs — drain ready
tasks, advance the virtual/real clock to the next timer deadline, poll
host futures, repeat until idle or trap. The loop is capped at 1 000 000
turns, so a program that never idles fails loudly instead of hanging.

The run compiles the whole offered world before it looks for the
designated offer function — a package whose sources declare only host
rows compiles clean and stops at the ordinary `no `offer function` —
nothing to run` refusal; its rows are for an embedder's policy/engine
to bind ([host functions](host-fns.md)).

## `new`

```sh
rut new hello            # scaffold a hello-world module directory
```

Scaffolds a hello-world module directory in **three files**: the
manifest with the five repo packages as per-package immutable registry
**`version` rows** (`0.2.0`, lockstep with the workspace) and the
canonical placeholder registry origin `"https://registry.example"` (a
release/bake substitutes the deployed origin), the matching `rut.lock`
(lock-v2 registry pins), and the root module `src/index.rut` — the same
bytes as [your first rut program](../quick-start/first-program.md).
Against that registry, `rut install hello` fills the global dep store
once (five source zips, each carrying its declared provider artifacts),
then `rut run hello` prints `hello, rut!`.

Behavior:

| item | behavior |
|---|---|
| package name | derived from the target's basename — bare `[a-zA-Z0-9_]+`, non-empty (the manifest's law). An illegal name is refused, never sanitized (exit 2) |
| clobber refusal | a target already holding a `rut.jsonc`, a `src/index.rut`, or a `rut.lock` is refused (exit 2, naming the file) — other pre-existing files are fine |
| parents | created as needed — `rut new a/b/hello` works |
| files written | `rut.jsonc` — the derived name, registry placeholder, and the five packages as `version: "0.2.0"` rows; `rut.lock` — the packages' lock-v2 registry pins (`pkg`/`version`/`url`/`sha256`); `src/index.rut` — the ink hello |
| first run | **refuses** against an unreachable registry: `rut run`/`rut pack` never download — `rut install <dir>` resolves the five versions through the registry (or `--locked` re-warms the same pins without alias resolution), then every run reads the store only |

The scaffold manifest (verbatim shape — `crates/rut-cli/template/`):

```jsonc
{
  // hello — scaffolded by `rut new`: a runnable hello-world module dir.
  // The five repo packages are declared as per-package immutable registry
  // version rows (0.2.0, lockstep with the workspace); the template's
  // canonical registry origin is a placeholder a release/bake substitutes
  // with the deployed REGISTRY_ORIGIN. Pins live in `rut.lock` beside this
  // manifest (`rut install` writes/pins them; run and pack are offline).
  "name": "hello",
  "registry": "https://registry.example",
  "deps": {
    "ink": { "version": "0.2.0" },
    "flow": { "version": "0.2.0" },
    "json": { "version": "0.2.0" },
    "http": { "version": "0.2.0" },
    "sse": { "version": "0.2.0" }
  }
}
```

The `rut.lock` rows carry the exact canonical URLs
`https://registry.example/api/v1/packages/<pkg>/versions/0.2.0/pkg.zip`
with the corresponding sha256 digests; `src/index.rut` is the ink hello:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("hello");
    let name = "rut";
    log.info(f"hello, {name}!");
}
```

## `install`

```sh
rut install                    # resolve the url/registry deps of the working directory, write rut.lock
rut install app/               # resolve the url/registry deps, write rut.lock
rut install app/ --locked      # CI: verify against rut.lock, write nothing
```

Resolves the closure's url and registry deps and **pins them in
`rut.lock`** — the pin ledger beside the walk root's `rut.jsonc`, one
per root, **committed**: it is what makes everyone's build resolve the
same source zips. The lane: collect every url/registry row the closure
declares (the walk's own collection — path deps' rows are collected with
it, so the root's lock pins the whole closure).

- **Plain install** resolves each registry `version` descriptor through
  the public metadata API, requires the canonical exact-version URL to
  belong to the declared registry origin and the exact version to
  satisfy the request, downloads that exact URL, and requires the bytes
  to hash to the metadata `sha256`. Each cache-first fetch is
  sequential; the whole graph is mount-validated against the **computed**
  pins before `<dir>/rut.lock` is written atomically.
- **`--locked`** verifies the existing lock: a registry manifest row is
  mapped to a locked row only when its package, registry origin, and
  exact version satisfy the manifest's requested version/alias — no
  metadata request and no alias resolution. The pinned URL is fetched if
  the store is cold and its bytes must match the pinned `sha256`.

A source zip argument is refused (exit 2): a packed archive is closed —
there is nothing to install; install from the project directory that
declares the deps. The only lock format is version 2: any other
`format_version` refuses loudly (`format_version: expected 2, found 1`)
and is never migrated, rewritten or cleaned — both plain and `--locked`
install leave the file untouched.

The lock is machine-generated and **byte-deterministic** — version 2,
rows sorted by url, fixed field order `pkg`/`version`/`url`/`sha256`
for a registry row and `pkg`/`url`/`sha256` for a direct url row, a
header comment, a trailing newline. The url is the identity (the fetch
key); `pkg` is display-only. Parsing is JSONC-lenient; value errors are
path-targeted. An empty closure still writes the empty-deps lock.

Every install (`--locked` included) also writes the **builtin mirror** —
the one engine-embedded tree at `$RUT_HOME/builtin/`, a byte-exact copy
of the engine's embedded sources, which the editor's builtin jumps
resolve against: a missing or skewed copy drops those jumps (never a
wrong one) until the next install heals it.

The streams: progress on **stderr**, summaries on **stdout**:

```text
install: ink — downloading https://registry.example/api/v1/packages/ink/versions/0.2.0/pkg.zip
install: ink — downloaded (… bytes)
install: 1 url deps resolved — 1 downloaded, 0 cache hits (… bytes total)
rut.lock written: 1 rows (1 added, 0 changed, 0 dropped)
```

A warm cache prints `install: ink — cache hit (… bytes)`; an identical
lock prints `rut.lock unchanged (N rows, no drift)` and writes nothing.
`--locked` never writes and never evicts: it fetches/verifies/evicts as
needed and verifies every row against the existing lock — the CI gate.
Its cases:

| `--locked` case | behavior |
|---|---|
| lock fresh | `install: N url deps verified against rut.lock — …`, exit 0 |
| no lock, non-empty closure | ``install: no rut.lock in <dir> — run `rut install` first``, exit 2 |
| no lock, empty closure | passes lockless |
| a dep's url has no lock row | the `+` diff row, exit 2 |
| fetched bytes break the lock's pin | the `~` row, exit 2, naming both hashes |
| a lock row no dep names anymore | the `-` row, exit 2 |
| a registry manifest request outside the pinned version/origin | refusal naming `rut.lock untouched`, exit 2; no metadata requested |

Any drift prints `install: --locked found drift, rut.lock untouched:`
and the diff block; the lock file on disk is byte-for-byte what it was.

**Concurrent installs serialize per project.** Before touching
anything — every mode, `--locked` included — `install` takes an
exclusive, kernel-enforced lock at
`$RUT_HOME/locks/<sha256(canonical project path)[:16]>.lock`. A second
install on the same project waits, announcing it on stderr, and
proceeds when the holder finishes (a crashed/Ctrl-C'd holder releases
automatically; the lock rides the file descriptor). A holder that
outstays **10 minutes** fails the wait loudly. Readers never lock:
`run`/`pack` and the editor read the store lock-free.

### The global dep store

| item | behavior |
|---|---|
| store root | `$RUT_HOME/deps/<name>@<sha256[:16]>/` — `RUT_HOME` overrides the home (`~/.rut` default), the pin IS the address. Each dep dir holds `artifact.zip` (the pinned source zip — the only package artifact), `meta.json` (name, url, full sha256, `format_version` 2; readers never re-hash), and `unpack/` (the extracted source tree every url dep mounts from). No per-project dep cache lands beside a project |
| install locks | `$RUT_HOME/locks/<sha256(canonical project path)[:16]>.lock` — `install`'s per-project mutex; readers never lock and the store stays lock-free |
| store-first | a hit never touches the network |
| miss (install) | GET (redirects on) under hard timeouts (10 s connect, 60 s whole request), non-2xx is a loud error, a size cap refuses; registry rows first resolve metadata (plain mode only), check canonical URL/version, and require metadata digest agreement; the publish is verify-then-rename (tmp sibling + atomic rename) |
| miss (run/pack) | the loud install-first refusal — run and pack never download |
| poisoned entry | the pin is the loader's law at the mount door — the CLI deletes the store dir whose meta names that url and exits 2 — the next `install` re-fetches and heals |

The wire is `rut-native`'s `http` feature (default on) — a build with
`default-features = false` (wasm graphs) has no transport and a store
miss on the download lane errors loudly instead of networking.

## `fmt`

```sh
rut fmt src/            # rewrite in place
rut fmt --check main.rut
```

The canonical formatter. Behavior:

- a **directory** argument is walked recursively; every `.rut` file is
  collected (sorted) and formatted;
- style comes from the nearest ancestor `rut.jsonc`'s `style` block; no
  manifest → defaults ([project structure](project-structure.md));
- a file that does not parse clean is **refused** (diagnostics listed,
  nonzero exit) — fmt never reformats on a parse error;
- the formatted text is **re-parsed before it is written**: an output
  that does not parse clean refuses the write
  (`fmt: <file>: the formatted text does not parse clean`) and the file
  is left untouched — fmt never writes what it cannot read back;
- default mode rewrites in place and prints `formatted: <path>` per
  changed file;
- `--check` writes nothing: it prints `unformatted: <path>` for each
  would-change file and exits nonzero, or `fmt: N file(s) formatted` when
  everything is clean.

## `pack`

```sh
rut pack plugins/server                       # -> plugins/server.zip
rut pack plugins/server -o /tmp/server.zip    # pick the output
```

Packs a module directory into **one deterministic artifact** — same
input, same bytes — the **source zip**: `rut.jsonc` at the zip root, the
module tree under `src/`, the package's declared external provider
artifacts under `host/<channel>/…` (for packages with external host
rows), and every dep embedded as its own source tree under
`deps/<name>@<fp16>/` ([source packages and the source zip](source-zip.md)).
A `{ "kind": "rust", "abi": 1 }` row adds no file or bytes to the zip —
the manifest row rides unchanged and still enters `Spec`/the zip digest;
any file under `host/rust/` is refused as undeclared. The artifact is
always source — plus declared external opaque provider binaries, never
compiled guest wasm output and never package JS glue.

`-o` overrides the default sibling output (`<dir>.zip`). The packer
never downloads: a url dep missing from the global dep store refuses
naming `rut install` (exit 2). A package whose manifest cannot be
rewritten cleanly — a dep row with no embedded tree, a row the closure
and the manifest disagree on — refuses at the same door. Provider files
must be regular files at the exact declared channel paths; undeclared
files under channel dirs and missing/traversal/symlink files refuse.

**The source zip's manifest is rewritten at pack.** Every `[deps]`
descriptor (and every root `[dev-deps]` row) becomes
`{ "path": "deps/<name>@<fp16>" }` — `url` and registry `version`
descriptor fields and external `path` values drop, the manifest's
top-level `registry` origin is removed, the package's own release
`version` stays, the row keys stay, and comments outside the replaced
descriptor blocks ride. Provider descriptors (`host.providers`) are never
rewritten. The dep dirname is the **content identity**: the first 16
lowercase hex of sha256 over the package's own rewritten manifest
(including any `kind: "rust"` row bytes), its `src/**.rut` sources, and
its declared external provider artifact paths+bytes (path-framed,
path-sorted; a rust row has no file entry); two identities of one name
coexist side by side.

Pack-time tree gates: a `.rut` outside a `src/` shell refuses; an
undeclared `.rut` under `src/` refuses.

## `provider`

```sh
rut provider build <package-dir>...
rut provider build --workspace [--root <dir>]
rut provider build --check --workspace
```

Builds or checks the package-local external provider artifacts declared
in each `rut.jsonc`'s `host.providers` ([providers — build
lane](providers.md#build-lane-and-source-layout)). It resolves the
declared source crate (`pkgs/<name>/host/` or `<package-dir>/provider/`),
builds each declared target with the pinned stable `1.100.0` toolchain
and flags (`wasm32-wasip3` component for `wasi` via `cargo build
--release --locked --target wasm32-wasip3` with the component recipe,
`wasm32-unknown-unknown` core module for `web-wasm` with the core MODULE
flags, host triple cdylib for `native`), copies to the declared
`host/<channel>/…` path, and validates with `rut-wasmcheck`: `wasi`
components through the component provider validator against the
manifest's declared imports, `web-wasm` through the core-module validator,
native unchanged. `wasm32-wasip3` must be installed for the pinned
toolchain (`scripts/preflight-toolchains.sh` installs it; the old
`wasm32-wasip1` preview1 target is not a provider target). A
`{ "kind": "rust", "abi": 1 }` row has no
artifact to build, check, or lock: a rust-only manifest is a clean no-op
(`0 artifact(s) across 0 package(s)`, writes no artifact tree and no
`provider.lock.json`), a mixed rust + `web-wasm` manifest builds/checks
only the web-wasm row, and `provider.lock.json` has no rust entries — a
lock entry naming `kind: "rust"` is refused loudly. `--workspace`
discovers every package dir with `host.providers` under `--root`
(pruning `target/`, `.git`, `node_modules`, `.rut`, scratch/temp dirs,
hidden dirs; never following symlinks). `--check` byte-compares wasm
rebuilds and validates native artifacts against the root
`provider.lock.json` (sha256/recipe/ABI/flags; wasi entries carry target
`wasm32-wasip3`, the component channel artifact path, component sha256,
and the pinned component recipe; container verification runs in CI with
the pinned image digest). Output:

```text
provider: <artifact path> (<kind>/<target>)
provider build --check: N artifact(s) across M package(s)
```

## `publish`

```sh
rut publish app/ --registry https://registry.example --tag app@v1.2.3
```

Publishes one exact package version to the package registry. The
manifest must declare `name` and a strict canonical `version` (`x.y.z`).
When `--tag` is given it must equal exactly `<name>@v<version>` — the
GitHub Release workflow passes `$GITHUB_REF_NAME`. `--registry` is a
canonical `http(s)` origin (`scheme://host[:port]`, no path, query,
fragment, or trailing slash).

The machine token comes only from `RUT_OIDC_TOKEN` (never argv or
logs); the release workflow mints it with audience equal to the
registry origin after building `rut` and running `provider build
--check`. The command first GETs the public exact metadata at
`/api/v1/packages/<name>/versions/<version>`: an existing version exits
`0` without packing or uploading. A `404` packs that one package with
the deterministic source-zip packer (declared external provider
artifacts included; a `kind: "rust"` declaration rides only as manifest
bytes, with no artifact file added) and PUTs it with `Authorization:
Bearer` and `Content-Type: application/zip`.
Outcomes: `201` published, `200` unchanged, any other answer renders the
server's error envelope loudly (exit `1`) — `409 version_exists`,
`403 no_trusted_publisher`, `404 package_not_found`, `429 rate_limited`.

## `dump`

```sh
rut dump main.rut
```

Prints the compiler's view of one file:

```text
== AST ==
…flattened tagged AST dump…
== WASM ==
wasm: N bytes, static_end=0x…, table_size=…
offer main -> rut_offer_0 (0 params)
demand pkg::leaf h…
```

The AST readback comes from the frontend; the `== WASM ==` section is
the structured summary of the emitted guest module (functions/imports/
exports/offers/demands/table/static sizes), never an instruction listing.
Compilation is the same single-module pipeline `run` uses, minus
execution.

## Inputs

One parse mode — every tool takes the same grammar:

| input | `run` | `fmt` | `dump` |
|---|---|---|---|
| a package directory | the package's designated `offer function` | formats every `.rut` under it | — |
| its packed source zip (`.zip`) | the package's designated `offer function` | — | — |
| a loose `.rut` file | refused | formats the file | AST + WASM of the module |

## Exit codes

| code | meaning |
|---|---|
| `0` | success |
| `1` | compile diagnostics; no program emitted; engine boot failure; a trap at run; `fmt` refuses a file that does not parse; `fmt --check` found drift; a `pack` output-write failure; a `publish` server/network error; a provider build/check refusal |
| `2` | usage errors (missing arguments); unreadable input file; `run` on an input that is neither a module directory nor a source zip; a url dep missing from the global dep store (the install-first refusal); `fmt` finds no `.rut` files under a directory; a url dep the root's `rut.lock` does not pin or whose bytes break the pin; `install` on a path that is not a module directory; `install --locked` drift; `new` onto an existing manifest/lock/root module or an illegal package name; a `pack` refusal (a `.rut` outside `src/`, an undeclared module, a dep row the closure cannot embed, an unembedded url dep); a `publish` input refusal; registry install refusals |

Diagnostics go to stderr; success summaries (`pack`'s packed line,
`install`'s lines and lock reports, `provider`'s artifact lines) go to
stdout.

## Notes

- The CLI binds on behalf of the program, but it never injects names the
  program did not declare: a program that never spells
  `import { Logger } from "ink"` gets no logger. The async surface is
  `builtin`'s own, auto-mounted into every compile.
- Native providers are default-deny for every host, CLI included: pass
  `--allow-native-provider <package>` for a package whose native target
  the program needs. WASI 0.3 component providers are the portable
  default and need no flag under the default `wasi:cli`/`wasi:clocks`/
  `wasi:random`/`wasi:http` grants; filesystem/sockets capabilities need
  embedder policy grants/preopens. Browser `web-wasm` providers are
  selected by the wasm engines and need no flag. A `kind: "rust"` declaration is
  declaration-only in `pack`/`publish`/`install`/`provider build`, but
  the CLI has no in-process Rust provider registration: running a
  rust-declared demand here fails at boot and belongs to a Rust embedder
  ([embedding and native modules](embedding.md)).
- `run` on a module directory is the deployment path for development;
  `pack` + `run <mod.zip>` is the shipping path — both run the identical
  contract ([loading and the embed loop](loading.md)).
