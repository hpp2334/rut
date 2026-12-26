# The rut CLI

The `rut` binary is the toolchain's command-line face. It is also a
**full host**: running a program walks its directory, offers the tree
packages its surface names, binds the standard native bodies, and
drives the async loop — the same contract an embedded host implements
([embedding and native modules](embedding.md)).

It is the **temporary-run** lane: running package directories and their
packed source zips, `fmt`, `dump`, `pack`. The intended consumption path is depending on the engine
crates from your own project through a Cargo git dependency
([installation](../quick-start/installation.md)) and embedding the VM
([embedding and native modules](embedding.md)) — this page documents the
binary itself. To get the binary: `cargo install` from git, `cargo install --path` from a
checkout, or a plain `cargo build --release`
([installation](../quick-start/installation.md)).

```sh
rut run [<dir | package.zip>] [--offer <function>] [--fuel N]
rut new <dir>
rut install [<dir>] [--locked]
rut publish <dir> --registry <origin> [--tag <name>@v<version>]
rut fmt <file.rut | dir> [--check]
rut pack <dir> [-o out]
rut dump <file.rut>
```

The arg surface is clap: `rut --help` prints the commands, `rut
<command> --help` the flags. `run` and `install` take their `<dir>`
optionally — omitted, both act on the working directory (`.`): inside
a module directory, `rut run` runs it and `rut install` pins it.
Running `rut` with no subcommand prints
the help to stderr and exits 2; a parse error — an unknown flag, a
dangling flag value, an unparsable `--fuel` — is the same exit 2 with
clap's message. The usage sketch above stays the quick map.

## `run`

Compiles and executes. Two input forms — every rut program is a module
directory ([project structure](project-structure.md)), so there is no
loose-file shape:

| input | pipeline |
|---|---|
| `dir` (a module directory with `rut.jsonc`) | the walk packs the whole closure into a source zip in memory, `Bundle::parse` stages it as source pkgs, and the run chain compiles the program (the deterministic reference — [the compilation model](compilation-model.md)) and drives it. There is no run cache: every run compiles the sources it was given. A host-rooted directory refuses at the door — a host root is a declaration leaf, nothing to run |
| `mod.zip` (a packed source zip) | the same contract packed: the bytes parse straight into the program value, no cache lane ([source packages and the source zip](source-zip.md)) |

The **install-first law**: `run` and `pack` never download. Before the
walk, every url dep the closure declares must already sit in the
global dep store — a missing set is one aggregated refusal (exit 2)
naming each dep and the fix: ``run: 1 url dep not in the global dep
store — run `rut install` first:`` (one `spec — url` line per dep).
[`install`](#install) is the only downloading lane; everything after
the gate — the walk, the mount door's pin
check, the compile, the drive — reads the store only, cache-only and
hermetic.

Anything else is refused at the door (exit 2): a loose `.rut` file is
not a runnable unit — give the directory a `rut.jsonc` naming the
package (`{"name": "…"}` — the root module is `src/index.rut` under it;
JSONC: `//` comments and trailing commas are legal), or run its packed
source zip.

Flags and defaults:

| item | behavior |
|---|---|
| `--offer <function>` | name the `offer function` to run. Without the flag: exactly one `offer function` runs the program; several refuse to guess (exit 1, naming the set); none reports `no `offer function` — nothing to run (declare one: `offer function main() { .. }`)` — a library shape compiles clean, the designation is where the run stops. A named function that is not an offer function is a loud error |
| `--fuel N` | cap the op budget per turn. Fuel is opt-in: without the flag the run is uncapped; a missing or unparsable value is a loud error (exit 2) — no silent default |
| heap limit | fixed at 64 MiB, charged at every heap allocation |
| interrupts | no interrupt lane and no interrupt knob: a runaway program is bounded by the opt-in fuel budget (the per-op tick), never preempted |

Bodies bound by `run` — the binary installs `pkg.hosts` of the package
crates it links (each rides the chain as a `.host(..)` binding; a
package crate's zip is never mounted here — the program's own sources
come from its manifest):

| bodies installed | purpose |
|---|---|
| `rut_ink::pkg(sink: stdout).hosts` | the logger; silent no-op unless the program uses `ink` |
| `rut_strbuild::pkg().hosts` | the string-builder rows |
| `rut_http::pkg().hosts` | the HTTP lanes |

Execution: the **designated offer function** is called once with no
arguments and a `()` expectation — an offer function that declares parameters
or a result arrow traps at the boundary instead of running. There is no
`main` convention: the offer function's name is whatever it declares, and
without `--offer` exactly one `offer function` must exist. Then the async
driving loop runs — drain the ready queue, advance the virtual clock to
the next timer deadline, repeat until no frames and no pending work
remain. The loop is capped, so a program that never idles fails loudly
instead of hanging.

The run compiles the whole offered world before it looks for the
designated offer function — a package whose sources declare only host rows
compiles clean and stops at the ordinary `no `offer function` — nothing to
run (declare one: `offer function main() { .. }`)` refusal; its rows are
for the embedder to bind
([host functions](host-fns.md)).

## `new`

```sh
rut new hello            # scaffold a hello-world module directory
```

Scaffolds a hello-world module directory in **three files**: the
manifest with the seven repo packages as **unpinned** url deps, the
matching `rut.lock` (the packages' pins), and the root module
`src/index.rut` — the same bytes as
[your first rut program](../quick-start/first-program.md).
`rut install hello` fills the global dep store once (seven source zips),
then `rut run hello` prints `hello, rut!`.

Behavior:

| item | behavior |
|---|---|
| package name | derived from the target's basename — bare `[a-zA-Z0-9_]+`, non-empty (the manifest's law). An illegal name is refused, never sanitized (exit 2) |
| clobber refusal | a target already holding a `rut.jsonc`, a `src/index.rut`, or a `rut.lock` is refused (exit 2, naming the file) — other pre-existing files are fine |
| parents | created as needed — `rut new a/b/hello` works |
| files written | `rut.jsonc` — the derived name plus the seven repo packages as unpinned url deps (source zips; the committed pins are rollout inputs — the live registry cutover regenerates them); `rut.lock` — the packages' pins in lock format version 2, rendered through the lock grammar ([`install`](#install) is its re-writer); `src/index.rut` — the ink hello |
| first run | **refuses**: `rut run`/`rut pack` never download — `rut install <dir>` fetches the seven packages (7 source zips) into the global dep store (with progress; `--locked` re-warms the same set without writing the lock); then every run reads the store only |

The three created files, for `rut new hello` — all verbatim:

```text
{
  // hello — scaffolded by `rut new`: a runnable hello-world module
  // dir — the manifest carries the deps, and `src/index.rut` is the root
  // module the loader mounts.
  //
  // THE PACKAGES: the seven repo packages as source-zip url rows
  // — source compiles with YOUR toolchain, so the zip never goes stale:
  // there is no compiled artifact to fall out of date.
  // The pins live in `rut.lock` beside this file (machine-generated:
  // the scaffold wrote them; `rut install` re-pins after a dep edit —
  // the sha256 key is retired from manifest rows). Unused deps are
  // legal: a source pkg compiles only as part of the closure — there
  // is no separate binary to carry a dead dep — so this hello (ink
  // only) runs clean with the full set declared.
  "name": "hello",
  "deps": {
    "ink": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/ink.zip" },
    "flow": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/flow.zip" },
    "json": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/json.zip" },
    "strbuild": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/strbuild.zip" },
    "futures": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/futures.zip" },
    "http": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/http.zip" },
    "sse": { "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/sse.zip" }
  }
}

// hello/rut.lock
// rut.lock — generated by `rut install`; commit it. Rows sorted by url;
// the sha256 is law at the mount door on every load.
{
  "format": "rutlock",
  "format_version": 2,
  "deps": [
    { "pkg": "flow",     "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/flow.zip",     "sha256": "7fd2d47421e17df567606ca816b9352495fed28571277d359771c84416aba587" },
    { "pkg": "futures",  "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/futures.zip",  "sha256": "fcaebf6ac411ff70810db41da2c84f9bd148092299f2f88312e1a8d15479739d" },
    { "pkg": "http",     "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/http.zip",     "sha256": "75684cdeba176cd9a3cea9c5e46839a51e5300a5abf9de04ece3873b6d2a59ff" },
    { "pkg": "ink",      "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/ink.zip",      "sha256": "a62a6b6d6adbecfcfef5149480391549a5b0e34a7d2606125bd09067e1ac3796" },
    { "pkg": "json",     "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/json.zip",     "sha256": "c8d6a88dce38003d9de590366313068fa1b35ea3a21ad7dd50318b7394fc7eb7" },
    { "pkg": "sse",      "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/sse.zip",      "sha256": "0ee07baacb8d76e9cf6c8f18d2850ffa1fd50ef14944382c167db628871dcd14" },
    { "pkg": "strbuild", "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/strbuild.zip", "sha256": "24915c87c2117a554bb796894f6aacfb5025932fe402a11e07530afca141c0a5" }
  ]
}

// hello/src/index.rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("hello");
    let name = "rut";
    log.info(f"hello, {name}!");
}
```

## `install`

```sh
rut install                    # resolve the url deps of the working directory, write rut.lock
rut install app/               # resolve the url deps, write rut.lock
rut install app/ --locked      # CI: verify against rut.lock, write nothing
```

Resolves the closure's url and registry deps and **pins them in
`rut.lock`** — the pin ledger beside the walk root's `rut.jsonc`, one
per root, **committed** (like Cargo.lock): it is what makes everyone's
build resolve the same bytes. The lane: collect every url/registry row
the closure declares (the walk's own collection — a path dep's rows are
collected with it, so the root's lock pins the whole closure).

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
declares the deps. Plain install also rewrites lock format version 1
into version 2; `--locked` refuses a v1 lock loudly (`format_version:
expected 2, found 1`).

The lock is machine-generated and **byte-deterministic** — version 2,
rows sorted by url, fixed field order `pkg`/`version`/`url`/`sha256`
for a registry row (exact version) and `pkg`/`url`/`sha256` for a
direct url row (no version field), a header comment, a trailing newline
— so the same closure renders the same bytes and the file diffs cleanly.
The url is the identity (the fetch key; one url, one row); `pkg` is
display-only (the first dep name that spelled the url). Parsing is
JSONC-lenient like the manifest's (comments and trailing commas legal —
hand-edits load), and the value refusals are path-targeted
(`deps[1].sha256: must be 64 hex digits…`). An empty closure still
writes the empty-deps lock: the record that the closure resolved to
nothing.

Every install (`--locked` included) also writes the **builtin
mirror** — the one engine-embedded tree at `$RUT_HOME/builtin/`,
a byte-exact copy of the engine's embedded sources, which the editor's
builtin jumps resolve against: a missing or skewed copy drops those
jumps (never a wrong one) until the next install heals it.

The streams: progress on **stderr**, summaries on **stdout** —

```text
install: ink — downloading https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v26/dist/std/ink.zip
install: ink — downloaded (2931 bytes)
install: 1 url deps resolved — 1 downloaded, 0 cache hits (2931 bytes total)
rut.lock written: 1 rows (1 added, 0 changed, 0 dropped)
```

(a warm cache swaps the miss pair for one `install: ink — cache hit
(2931 bytes)` line — no fake re-download flash; a re-run over an
identical lock prints `rut.lock unchanged (1 rows, no drift)` and
writes nothing).

`--locked` never writes and never evicts: it fetches the same closure
and verifies every row against the existing lock — the CI gate. A
store miss still downloads (the same verify-then-publish), so
`--locked` also warms the store on misses without writing the lock —
the CI warm-up while the network is up, and the later offline `run`
hits only the store.

| `--locked` case | behavior |
|---|---|
| lock fresh | `install: 1 url deps verified against rut.lock — 0 downloaded, 1 cache hits, 0 drift`, exit 0 |
| no lock, non-empty closure | the install recipe, exit 2: ``install: no rut.lock in <dir> — run `rut install` first`` |
| no lock, empty closure | passes lockless — a no-dep project needs no lock |
| a dep's url has no lock row | the `+` diff row, exit 2: ``+ <url> (dep `X` has no rut.lock row)`` |
| fetched bytes break the lock's pin | the `~` row, exit 2 — it names the url and BOTH hashes: ``~ <url> (dep `X` pins <lock sha>, the fetched bytes hash to <served sha>)`` |
| a lock row no dep names anymore | the `-` row, exit 2: ``- <url> (no dep names this url anymore)`` |
| a registry manifest request outside the pinned version/origin | refusal naming `rut.lock untouched`, exit 2; no metadata requested |

Any drift prints `install: --locked found drift, rut.lock untouched:`
and the diff block; the lock file on disk is byte-for-byte what it was.

**Concurrent installs serialize per project.** Before touching
anything — every mode, `--locked` included — `install` takes an
exclusive, kernel-enforced lock at
`$RUT_HOME/locks/<sha256(canonical project path)[:16]>.lock` (the
canonical dir's hash, so symlinked spellings share one lock; different
projects install in parallel). A second install on the same project
waits, announcing it on stderr —

```text
rut: waiting — another install holds this project (pid 1234, started 14:03)
```

— and proceeds when the holder finishes (a crashed or Ctrl-C'd holder
releases automatically; the lock rides the file descriptor). A holder
that outstays **10 minutes** fails the wait loudly, naming the holder's
pid and command as recorded in the lockfile. Readers never lock:
`run`/`pack` and the editor read the store lock-free — content
addressing makes concurrent reads safe by construction.

### The global dep store

`install` fills the store — the online lane; `run`/`pack` read the
same store with the wire off:

| item | behavior |
|---|---|
| store root | `$RUT_HOME/deps/<name>@<sha256[:16]>/` — the global dep store: `RUT_HOME` overrides the home (`~/.rut` the default), the pin IS the address (the bare `<name>@<pin16>`: the manifest row's name + the lock pin's first 16 hex digits). Each dep dir holds `artifact.zip` (the pinned source zip as downloaded — the only package artifact), `meta.json` (the verification surface: name, url, the full sha256, and `format_version` 2; readers never re-hash), and `unpack/` (the extracted source tree — the directory package every url dep mounts from). No dep cache lands beside a project: the project stays `rut.jsonc` + `rut.lock` + `src/` ([loading](loading.md)) |
| install locks | `$RUT_HOME/locks/<sha256(canonical project path)[:16]>.lock` — `install`'s per-project kernel-enforced mutex (stable files, created if missing; a future `--gc` prunes the accumulation). Readers never lock, and the store itself stays lock-free — content addressing + idempotent publishes make concurrent installs on DIFFERENT projects safe in parallel |
| store-first | a hit never touches the network — offline reloads are the point |
| miss (install) | GET (redirects on) under hard timeouts (10 s connect, 60 s whole-request — a stalled host fails loudly, never hangs), non-2xx is a loud error, a size cap refuses without buffering; registry rows first resolve metadata (plain mode only), check canonical URL/version, and require metadata digest agreement with the downloaded bytes; the publish is verify-then-rename — the whole dep dir (artifact + meta + unpack tree) fills a tmp sibling and lands by ONE atomic rename, so a reader never sees a partial dep |
| miss (run/pack) | the loud install-first refusal — run and pack never download |
| poisoned entry | the pin is the loader's law at the mount door — the pin's source is the root's `rut.lock`; when the door refuses, the CLI deletes the store dir whose meta names that url and exits 2 — the next `install` re-fetches and heals |

The wire is `rut-native`'s `http` feature (default on) — a build with
`default-features = false` (the wasm graphs) has no transport at all:
a store miss on the download lane errors loudly instead of networking.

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
  that does not parse clean refuses the write (`fmt: <file>: the
  formatted text does not parse clean`, nonzero exit) and the file is
  left untouched — fmt never writes what it cannot read back;
- default mode rewrites in place and prints `formatted: <path>` per
  changed file;
- `--check` writes nothing: it prints `unformatted: <path>` for each
  would-change file and exits nonzero, or `fmt: N file(s) formatted` when
  everything is clean.

## `pack`

```sh
rut pack plugins/server                       # -> plugins/server.zip
# packed plugins/server -> plugins/server.zip (… bytes)
rut pack plugins/server -o /tmp/server.zip    # pick the output
```

Packs a module directory into **one deterministic artifact** — same
input, same bytes — the **source zip**: `rut.jsonc` at the zip root,
the module tree under `src/`, and every dep embedded as its own source
tree under `deps/<name>@<fp16>/`
([source packages and the source zip](source-zip.md)). The artifact is
always source — every package packs the same way, its `src/` tree the
whole story.

`-o` overrides the default sibling output (`<dir>.zip`). The packer
never downloads: a url dep missing from the global dep store refuses
naming `rut install` (exit 2). A package whose manifest cannot be
rewritten cleanly — a dep row with no embedded tree, a row the closure
and the manifest disagree on — refuses at the same door.

**The source zip's manifest is rewritten at pack.** Every `[deps]`
descriptor (and every root `[dev-deps]` row) becomes
`{ "path": "deps/<name>@<fp16>" }` — `url` and registry `version`
descriptor fields and external `path` values drop (everything embeds),
the manifest's top-level `registry` origin is removed, the package's
own release `version` stays, the row keys stay, and comments outside
the replaced descriptor blocks ride. Registry rows resolve through
`rut.lock` only; `run` and `pack` never contact the registry. The dep dirname is the **tree
identity**: the first 16 lowercase hex of sha256 over the package's own
rewritten manifest and its `src/**.rut` sources (path-framed,
path-sorted); two identities of one name coexist side by side.

Pack-time tree gates: a `.rut` outside a `src/` shell refuses —
``rut code rides only under a `src/` shell — declare it (`mod …;`) and
move it under `src/`, or delete it`` — and an undeclared `.rut` under
`src/` refuses — ``nothing declares this module — `mod …;` it from its
parent or delete it``.

## `publish`

```sh
rut publish app/ --registry https://registry.example --tag app@v1.2.3
```

Publishes one exact package version to the package registry. The
manifest must declare `name` and a strict canonical `version` (`x.y.z`).
When `--tag` is given it must equal exactly `<name>@v<version>` — the
GitHub Release workflow passes `$GITHUB_REF_NAME`, whose release tag is
the same spelling. `--registry` is a canonical `http(s)` origin
(`scheme://host[:port]`, no path, query, fragment, or trailing slash).

The machine token comes only from `RUT_OIDC_TOKEN` (never argv or
logs); the release workflow mints it with audience equal to the
registry origin. The command first GETs the public exact metadata at
`/api/v1/packages/<name>/versions/<version>`: an existing version exits
`0` without packing or uploading. A `404` packs that one package with
the deterministic source-zip packer and PUTs it with
`Authorization: Bearer` and `Content-Type: application/zip`. Outcomes:
`201` prints published, `200` prints unchanged, and any other answer
renders the server's error envelope loudly (exit `1`) — `409
version_exists`, `403 no_trusted_publisher`, `404 package_not_found`,
`429 rate_limited`.

## `dump`

```sh
rut dump main.rut
```

Prints the compiler's view of one file: the `== AST ==` section followed
by `== IR ==` (per-function typed register tables and op listings).
Compilation is the same offered-world pipeline `run` uses, minus
execution and verification.

## Inputs

One parse mode — every tool takes the same grammar:

| input | `run` | `fmt` | `dump` |
|---|---|---|---|
| a package directory | the package's designated `offer function` | formats every `.rut` under it | — |
| its packed source zip (`.zip`) | the package's designated `offer function` | — | — |
| a loose `.rut` file | refused | formats the file | AST + IR of the module |

## Exit codes

| code | meaning |
|---|---|
| `0` | success |
| `1` | compile diagnostics; no program emitted; a VM verify failure; VM boot failure; a trap at run; `fmt` refuses a file that does not parse; `fmt --check` found drift; a `pack` output-write failure; a `publish` server/network error |
| `2` | usage errors (missing arguments); unreadable input file; `run` on an input that is neither a module directory nor a source zip (`.zip`); a url dep missing from the global dep store (the install-first refusal — `run`/`pack` never download); `fmt` finds no `.rut` files under a directory; a url dep the root's `rut.lock` does not pin, or whose fetched bytes break the lock's pin (the poisoned store entry is evicted); `install` on a path that is not a module directory (a zip included); `install --locked` drift, including the missing-lock refusal; `install` on a directory whose graph fails to mount against the computed pins; `new` onto an existing `rut.jsonc`/`src/index.rut`/`rut.lock`, or an illegal package name; a `pack` refusal — a `.rut` outside the `src/` shell, an undeclared `.rut` under `src/`, a dep row the closure cannot embed, a url dep the lock does not pin; a `publish` input refusal — missing manifest `version`, mismatched `--tag`, invalid registry origin, missing `RUT_OIDC_TOKEN`, or a pack refusal; registry install refusals — metadata digest/URL/alias disagreement, a registry request with no satisfying locked pin, or a v1 `rut.lock` |

Diagnostics go to stderr; the success summaries (`pack`'s packed line,
`install`'s resolved/verified lines and lock reports) go to
stdout.

## Notes

- The CLI offers and binds on behalf of the program, but it never
  injects names the program did not declare: a program that never spells
  `import { Logger } from "ink"` gets no logger; one that never offers the async packages
  has no launcher and `await` stays cold-poll inline
  ([builtin and the packages](packages.md)).
- The HTTP lane is native-only: the CLI build carries it, wasm builds do
  not.
- `run` on a module directory is the deployment path for development;
  `pack` + `run <mod.zip>` is the shipping path — both run the identical
  contract ([loading and the embed loop](loading.md)).
