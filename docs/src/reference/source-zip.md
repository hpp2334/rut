# Source packages and the source zip

A package's **source tree is its publication unit**. `rut pack` emits one
deterministic artifact — `<dir>.zip` — the **source zip**: the directory
grammar packed for travel. A source zip is not a compiled artifact and
carries no wire version: **it compiles with the consumer's toolchain**
([the compilation model](compilation-model.md)). That is the whole
sharing model — there is no object file, no archive, and no second
transport kind.

## Layout

A source zip is a package directory with every dep embedded:

```text
rut.jsonc                the manifest, REWRITTEN for publication (below)
src/…                    the module tree, exactly as authored
host/…                   declared external provider artifacts, at the exact
                           channel paths the manifest's host.providers names
                           (present only for external artifact rows; a
                           kind:"rust" row adds no file and host/rust is
                           not a channel)
deps/<name>@<fp16>/      every dep embedded as its own source tree
                           (rut.jsonc + src/… + its declared host/… files),
                           recursively closed
README, LICENSE, …       inert files at a package root — nothing reads
                           them; hand-made zips may carry them
```

The root's `rut.jsonc` is the only manifest at the zip root, and
`src/` is the only place `.rut` code rides. A package that declares
`host function` rows either declares external provider artifacts under
`host/<channel>/…` (the zip carries those commit bytes — opaque provider
binaries: WASI 0.3 components or `web-wasm` core wasm; never compiled
guest output and never package JS glue), or declares the
declaration-only
`{ "kind": "rust", "abi": 1 }` row. A `rust` row has no artifact file,
adds no file under `host/` or `host/rust/` (any file there is refused),
and adds no provider bytes to `Spec`; the manifest bytes including the
rust row still ride the zip and its digest. `rut pack`/`rut publish`/
`rut install` keep the declaration; external artifacts are rebuilt with
the plain cargo recipe ([providers](providers.md#building-provider-artifacts-with-cargo))
and validated at pack/boot, while a rust row has nothing to build or
check and no `provider.lock.json` entry. Every dep sits one level down
under `deps/<name>@<fp16>/` (including its own external provider files
and rust declaration), where the dirname is the dep's **content
identity**. A dep tree may itself carry `deps/` (the closure is embedded
whole), so the zip is closed: it compiles from its own bytes alone, and
loading it never fetches.

### The published manifest

Every `[deps]` (and root `[dev-deps]`) descriptor — `path`, `url`, or a
registry `version` row — is rewritten to the one canonical spelling:

```jsonc
{
  "name": "app",
  "version": "1.0.0",
  "deps": {
    "flow": { "path": "deps/flow@0123456789abcdef" },
    "ink":  { "path": "deps/ink@fedcba9876543210" }
  }
}
```

The `url` and `version` descriptor fields and external `path` values
drop — everything embeds — the row keys stay, and every comment outside
the replaced descriptor blocks rides. Provider rows (`host.providers`,
including a `kind: "rust"` declaration) are never rewritten. The
manifest's top-level `registry` origin is removed; the package's own
release `version` field stays. A published source zip carries no
registry reachability. The rewrite edits the one located JSONC tree's
member value spans (so duplicate keys and `{,}`/`[,]` refuse in the same
parser, and comments/trailing commas outside the replaced values are
preserved); the result is re-parsed through that same parser and compared
against the original, and any drift refuses at
pack (`normalize the manifest's dep rows and re-pack`). A url row the
walk *records as a miss* keeps its `url` spelling: the **driver's**
packer stages a partial but coherent zip, and the unbound import fails at
compile. The **CLI's** install-first gate is the other layer — it
refuses before packing when a declared url dep is absent from the store
([`rut pack`](#rut-pack)) — so the recorded-miss lane belongs to callers
that pack over a depot seam without that gate (an embedder, a test).

### The tree flavor of the identity

A dep dirname's `name@<fp16>` is the first 16 lowercase hex of sha256
over that package's own **rewritten** manifest, its `src/**.rut`
sources, and (when declared) its external provider artifact file paths
and bytes — each entry length-framed (path, then bytes) and sorted by
path, so boundary ambiguity cannot change the hash. External provider
bytes thereby change the package `Spec`/identity and the registry zip
digest; a `kind: "rust"` row has no file entry, so it contributes only
through the manifest bytes (changing the rust row changes the manifest
and `Spec`; adding one adds no artifact path). Pure-rut packages hash
exactly as before. Same source ⇒ same dirname, so a repack of an
unchanged group lands at the same directory, while two identities of one
name coexist side by side (different versions of one package travel in
one closure). `@` is not in the bare-name alphabet, so an identity can
never collide with a package name.

### Deterministic

STORE entries, fixed order, the DOS epoch — same input ⇒ byte-identical
zip. Published zips are therefore cacheable and pin-stable: `rut.lock`
pins their sha256 exactly like any other fetched bytes.

## The placement grammar

The zip is validated at both doors — the writer never emits what the
reader would refuse:

- **exactly one `rut.jsonc`, at the zip root** — a second root
  manifest refuses, and so does one anywhere but a package root (the
  zip root or `deps/<identity>/`);
- **`.rut` code only under a `src/` shell** — a `.rut` entry outside one
  refuses (``rut code rides only under a `src/` shell``);
- **declared external provider artifacts live only under their channel
  dirs** — `host/wasi/wasm32-wasip3/…`, `host/web-wasm/…` — and must
  match the manifest's `host.providers` rows; missing/undeclared/extra
  files there refuse. Any file under another channel directory (such as
  a leftover `host/<other>/` path) is undeclared and refuses at
  pack/load. A `kind: "rust"` row has no artifact path/file; any file
  under `host/rust/` is undeclared and refuses, and extra rust provider
  files refuse;
- **dep directories are identity-shaped** — `deps/<name>@<16 lowercase
  hex>/`;
- **inert files ride only at a package root** — any file name is fine
  there (nothing reads it), but a directory shaped where a file was due
  refuses;
- **slip hygiene** — no absolute paths, no `..`, no backslashes, no
  empty or dot components.

The reader accepts the zip essentials: every entry is CRC-32 verified
in-read, `STORE` and `DEFLATE` are the carried methods, zip64 refuses,
and explicit directory entries (trailing `/`) are skipped.

`rut pack` runs the tree gates on the directory it packs: a `.rut`
outside `src/` refuses (``rut code rides only under a `src/` shell``),
and an undeclared `.rut` under `src/` refuses (``nothing declares this
module``).

## The loading door

`rut_driver::Bundle::parse(&bytes)` is the **one** load door: it reads
the source zip, enforces the placement grammar, verifies every embedded
`deps/<identity>/` against the zip's own spelling, and stages every
package as a **source pkg** — nothing is compiled at this door. The
source zip and roundtrip keep both external artifact declarations and a
`kind: "rust"` declaration (which needs no artifact file or bytes). The
result is the program value (`rut_driver::Bundle`) the run chain mounts.
A directory answers the same bytes through the packer:
`Packer::builder(&fs, &depot).build().pack(&root)` (a rooted `Key`) yields `Packed`, and
`Bundle::parse(packed.bytes())` answers the program — the one-call
helper is `rut_native::dir_pkgs(dir)`
([loading and the embed loop](loading.md)).

Because a url dep mounts as its extracted tree (below), the store's
`unpack/` directory mounts as an ordinary directory package: its
rewritten `path` rows resolve inside the tree, and the tree is closed.
A url row inside an already-packed source zip is inert metadata — loading a
source zip never fetches.

## `rut run <mod.zip>`

`rut run` accepts either form of the same contract — a package directory,
or its packed source zip:

```sh
rut run app/            # packs the directory in memory, then parses it
rut run app.zip         # parses the packed source zip as-is
```

Both lanes end at `Bundle::parse` and compile in-process. There is no run
cache: every run compiles the sources it was given. A package whose
sources declare only host rows (no `offer function`) compiles clean and stops
at the ordinary refusal — `no `offer function` — nothing to run (declare one: `offer function main() { .. }`)`; its rows
are for the embedder to bind ([host functions](host-fns.md)) — and a run
never downloads:
every url dep must already sit in the global dep store ([the rut CLI](cli.md)).
`rut run` has no Rust host-provider registration door: a runnable program
with demands whose package declares `{ "kind": "rust", "abi": 1 }` fails
at native-engine boot with the missing-registration error naming the
package, `Spec`, and row count — it must run from a Rust embedder
registering `rust_provider`/`rust_provider_for` ([embedding](embedding.md)).
Packing such a package still succeeds; the declaration rides the manifest.

## `rut pack`

```sh
rut pack app/                         # -> app.zip beside it
rut pack app/ -o /tmp/app.zip         # pick the output path
```

`rut pack <dir>` walks the closure through the depot seam, embeds every
dep as source, rewrites the manifests, and emits the one deterministic
zip. It never downloads: a url dep missing from the store refuses naming
`rut install`. There is no mode flag and no symbol flag — the artifact is
source.

## The store

`rut install` fills the **global dep store**, and `run`/`pack` read it
with the wire off:

```text
$RUT_HOME/deps/<name>@<pin16>/
  artifact.zip    the pinned bytes as downloaded — the source zip
  meta.json       the verification surface: name, url, full sha256,
                    format_version 2 — readers never re-hash
  unpack/         the extracted source tree (zip entries laid verbatim)
```

`meta.json` is the meta grammar's v2: the artifact is always
`artifact.zip`, and the address is the bare `<name>@<pin16>` (the
manifest row's name + the lock pin's first 16 hex digits). A depot read
vouches the pin — `entry(name, sha, url)` checks the entry's metadata
against the lock on **every** load — and a miss is the loud `rut install`
recipe, never a fallback. Publishing is verify-then-rename: the whole
dep dir fills a tmp sibling and lands by one atomic rename, so a reader
never sees a partial dep. Readers never lock; the store stays lock-free
by content addressing, and installs serialize per project.

## Package publishing and the registry

Packages publish as **source zips** per exact version through the
package registry. The release tag `<name>@v<version>` triggers
`.github/workflows/publish-package.yml`, which resolves `pkgs/<name>/rut`,
mints a GitHub OIDC token with audience `REGISTRY_ORIGIN`, and runs:

```sh
RUT_OIDC_TOKEN=<token> rut publish pkgs/<name>/rut \
  --registry <REGISTRY_ORIGIN> --tag "$GITHUB_REF_NAME"
```

`rut publish` requires the manifest's `name`/`version` and checks the
public exact metadata first: an existing version exits successfully
without packing or uploading. Otherwise it packs that one package with
the deterministic packer and uploads the bytes with bearer auth. The
registry Worker is the immutability authority (`201` published, `200`
unchanged, `409 version_exists` for different bytes, `403
no_trusted_publisher`, `404 package_not_found`).

The old repo-wide release-tag/CDN mirror lane and its global cut/publish
scripts are gone from the tree; per-package releases publish through the
registry and consumers use the manifest `registry` + `version`
descriptors and the lock-v2 pins ([the package registry and
consumption](registry.md)). The release workflow builds `rut` first,
rebuilds the package's declared `wasi`/`web-wasm` provider artifacts
with the direct cargo recipes and flags, copies them to their channel
paths, and asserts
`git diff --exit-code -- "$pkg/host" provider.lock.json` before
publishing. `provider.lock.json` has no rust entries; a rust row is
declaration-only, has nothing to build or check, and the manifest bytes
carrying it still ride the published zip and its digest.

The laws:

- **Durable source zips.** The zips are packer output (deterministic —
  same input ⇒ byte-identical), and a published `(package, version)`
  never changes its bytes.
- **Everything rides closed.** A package zip embeds its own deps — an
  `sse` zip carries its `http` tree inside, so its
  event-stream surface resolves wherever it travels. `rut install` never
  walks into a fetched zip: the lock keeps direct rows only.
- **Generics compile at the consumer.** A source zip delivers by
  compiling: the consumer's toolchain compiles the embedded trees in its
  own closure, so a consumer-spelled `ArrFlow<Todo>` monomorphizes from
  source at the consumer's compile — there is no compiled ledger to
  consult.
- **Duplicate mounts are safe.** Two source zips may carry the same dep
  (two packages whose closures both carry `http`): the same
  identity mounts once (exact dedup), and two identities of one name
  coexist side by side. A bare import under several identities of
  one name is the loud ambiguity ([dependency kinds](dependency-kinds.md)).
