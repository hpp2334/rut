# The package registry and consumption

Packages publish as **source zips** per exact version through the
package registry (the Worker in `pkg-registry`). A package with external
provider rows carries its declared provider artifacts under `host/…`
alongside its sources, so the zip digest covers the provider bytes too;
a `{ "kind": "rust", "abi": 1 }` declaration adds no artifact file or
bytes — the manifest bytes carrying the rust row still ride the zip and
its digest, and pack/install/publish round-trip the declaration unchanged
([providers](providers.md), [source packages and the source zip](source-zip.md),
[host functions](host-fns.md)). A release tag `<name>@v<version>`
triggers `.github/workflows/publish-package.yml`, which pins stable
`1.100.0` with the wasm32 targets (`wasm32-unknown-unknown` +
`wasm32-wasip3`), **builds `rut` first**, rebuilds the package's declared
external provider artifacts with the direct cargo recipes and flags from
`scripts/wasm-flags.env` (copying them to their declared channel paths),
verifies native artifacts in the pinned container from
`scripts/provider-builder.env`, and asserts `git diff --exit-code --
"$pkg/host" provider.lock.json`; a rust row has no artifact to build or
check and no `provider.lock.json` entry. It then mints a GitHub OIDC
token with audience `REGISTRY_ORIGIN`, and runs `rut publish
pkgs/<name>/rut --registry <REGISTRY_ORIGIN> --tag "$GITHUB_REF_NAME"`
([the rut CLI](cli.md#publish)). Published versions are immutable: `201`
published, `200` unchanged, `409 version_exists` for a different digest,
`403 no_trusted_publisher`, `404 package_not_found`. `rut --version`
prints `rut <Cargo version>` only (the package versions are lockstep
with the workspace).

## Depending on registry packages

A manifest may name **one registry origin** and use `version`
descriptors in `deps`:

```jsonc
{
  "name": "app",
  "registry": "https://registry.example",
  "deps": {
    "flow": { "version": "1.2" },
    "json": { "version": "latest" }
  }
}
```

- `registry` is a canonical `http(s)` origin (`scheme://host[:port]`,
  no path, query, fragment, userinfo, or trailing slash).
- A dependency key is the package name. A `deps` descriptor accepts
  **exactly one** of `path` (a local directory), `url` (a direct remote
  source zip), or `version` (a registry request); `dev-deps` stays
  `path`-only.
- A `version` descriptor requires the manifest's top-level `registry`
  and must be one of:
  - exact `x.y.z`;
  - `x.y` — highest patch in that major/minor;
  - `x` — highest minor/patch in that major;
  - `latest` — highest version overall.

  Components are canonical non-negative decimals in
  `0..=4294967295`, with no leading zeros. Ranges, `v` prefixes,
  prereleases, and build metadata are not part of the grammar.
- Direct `url` rows and local `path` rows keep their existing behavior.

## What `rut install` does

### Plain install — resolves aliases

For each registry row the plain lane:

1. calls the public metadata endpoint
   `GET <registry>/api/v1/packages/<key>/versions/<requested>`;
2. requires the returned metadata package to match the key, the exact
   version to be canonical and satisfy the requested alias, and the
   canonical exact-version URL to equal
   `<registry>/api/v1/packages/<key>/versions/<exact>/pkg.zip` (it must
   belong to the declared registry origin);
3. downloads that exact URL, hashes the bytes, and fails if they
   disagree with the metadata `sha256`;
4. publishes the verified bytes into the global dep store and writes a
   **version-2 lock row**:

```jsonc
{ "pkg": "flow", "version": "1.2.3",
  "url": "https://registry.example/api/v1/packages/flow/versions/1.2.3/pkg.zip",
  "sha256": "<64 lowercase hex>" }
```

Re-running plain install resolves the alias again: when a newer patch
lands, `1.2` resolves it and the lock pin changes. Metadata digest
disagreement, a foreign/non-canonical URL, or an unsatisfying version
refuses loudly and publishes nothing.

### Locked install — verifies pins without alias resolution

`rut install --locked` never calls metadata and never resolves an
alias, and never fetches an unpinned URL (a `+` drift row before any
network access, `rut.lock untouched`). It maps each registry manifest row
to a lock row satisfying all of:

- the row's `pkg` is the manifest dependency key;
- the row is a registry row carrying an exact `version`;
- that exact version satisfies the manifest's requested version/alias;
- the row's pinned URL origin equals the manifest's declared
  `registry`.

It then fetches that pinned URL if the store is cold, verifies the
pinned `sha256`, and writes nothing. Before any depot or wire access it
also checks direct-url rows: an unpinned URL is `+` drift (exit 2,
`rut.lock untouched`) and is never fetched; a lock row whose `pkg`
disagrees with the manifest dep key is a `~` drift row naming the url and
both names. A manifest bump outside the pinned version/alias, a changed
registry origin, two dep keys naming one url, or any other drift refuses
(exit 2), names `rut.lock untouched`, and requests no metadata. A lock
with no satisfying row is the same refusal. A missing `rut.lock` is
empty; a present but unreadable/directory/dangling/non-UTF-8/malformed
lock is a loud exit-2 refusal naming the lock path, never treated as no
lock.

## Lock format version 2

`rut.lock` is the repo-committed pin ledger written by plain install:

- format is `"rutlock"` with `"format_version": 2`;
- a registry row carries `pkg`/`version`/`url`/`sha256` (exact
  version, canonical exact-version URL, full bytes digest);
- a direct `url` row keeps `pkg`/`url`/`sha256` (no `version` field);
- rows remain sorted by URL, byte-deterministic, and the url is the
  fetch key while `pkg` is the package identity — the manifest dep key
  equals the lock row's `pkg` equals the source zip's package name, and
  one url has one package name in a closure; `version` must be strict
  canonical `x.y.z`;
- lock JSONC uses the one located grammar: duplicate object keys are
  refused at the second key span (`path:line:col`) as well as duplicate
  URLs; a present lock that is unreadable, a directory, a dangling
  symlink, non-UTF-8, or malformed refuses loudly (absent means empty).

The only lock format is version 2; any other `format_version` is
refused loudly (`format_version: expected 2, found 1`) and is never
migrated, rewritten or cleaned — plain install leaves the file
untouched. Plain install compares the rendered lock bytes with the
existing bytes: a byte-identical lock (including the empty-deps lock)
prints `rut.lock unchanged (N rows, no drift)` and writes nothing,
leaving bytes/inode/mtime unchanged.

## Offline `run` and `pack`

`rut run` and `rut pack` keep using only the local dep store and
`rut.lock` — they never contact the registry and never resolve aliases.
A registry row resolves to its locked pinned URL exactly as in locked
install, and a missing store entry is the loud `rut install` refusal.

A packed source zip rewrites every dependency descriptor to
`{ "path": "deps/<name>@<fp16>" }`, **removes the manifest's top-level
`registry`**, and keeps the package's own release `version` field. A
packed source zip therefore contains no registry origin, no registry
dependency rows, and no registry reachability; loading it never
fetches. Provider rows (`host.providers`) are never rewritten: an
installed/packed package keeps its declared external artifacts or its
declaration-only `{ "kind": "rust", "abi": 1 }` row. `rut run` has no
Rust provider registration door, so a packaged program with demands
covered only by a rust row fails native boot with the missing-registration
error naming package/`Spec`/row count; a Rust embedder registers
`rust_provider`/`rust_provider_for` ([embedding](embedding.md)).

## Local testing

Registry tests are hermetic local HTTP fixtures (metadata JSON,
canonical zip, tampered digest/alias/URL cases) over the real
`rut install`/store/depot paths; they never deploy or touch external
networks. The `--locked` and offline `run`/`pack` probes assert the
registry receives zero metadata requests.
