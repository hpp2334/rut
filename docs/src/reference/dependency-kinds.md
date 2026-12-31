# Dependency kinds

Every package's `rut.jsonc` names the packages it relates to, and the
*kind* of each relation decides how — and whether — it mounts, and
whether the declarer may name it. Two tables, one grammar, strict
keys:

- **`deps`** — the transitively mounted dependencies — and the
  declaration table: a pkg may import exactly the names its manifest
  names.
- **`dev-deps`** — mounted only when building/testing the package
  itself (the program root), never in a consumer's world.

A package is either pulled transitively (`deps`) or held for
development (`dev-deps`) — never both. There is no third relation:
the strict-keys law refuses any other top-level key as an unknown key
— `manifest: unknown key 'peer-deps'` (or `'inline'`).

## The grammar

```jsonc
// pkgs/sse/rut/rut.jsonc — the reference shape
{
  "name": "sse",

  "deps": {
    "http": { "path": "../../http/rut" }
  }
}
```

- Keys are bare package names — the same `[a-zA-Z0-9_]+` law as `name`;
  a dep-table key outside it is a path-targeted manifest error.
- Manifest and lock text use one located JSONC grammar: duplicate object
  keys are refused everywhere at the second key span (`path:line:column:
  duplicate key \`key\` in deps`, or `line:column:` on the unnamed in-memory
  door), trailing commas are legal only after a member/value
  (`{,}`/`[,]`/`{"a":1,,}` refuse), and value errors stay path-targeted
  (`deps.gen: unknown key 'feats'`).
- A `deps` descriptor accepts exactly one source: `path` (a directory,
  relative to this manifest), `url` (a remote **source zip** over
  http(s) — the url's path must end `.zip`), or `version` (a registry
  package request — `x.y.z`, `x.y`, `x`, or `latest`, requiring the
  manifest's top-level `registry` origin) — more than one set, or
  neither, is the one-descriptor-one-source manifest error. Any other
  key is the strict-manifest error naming the path (`deps.gen: unknown
  key 'feats'`).
- A `dev-deps` descriptor is **`path`-only** — dev rows mount only for
  the declarer's own build walk (directories, never fetches); `url`,
  `optional`, and `lib` refuse as the unknown keys they are.
- A path-only row `{ "path": ".." }` is valid in both tables.
- **The cross-table law**: a name riding `deps` beside `dev-deps` is
  a manifest error naming both rows — *`flow` appears in both `deps`
  and `dev-deps` — a package is either pulled transitively or held
  for development, never both*.

## Url dependencies — the remote source kind

A `deps` descriptor may name a remote package instead of a directory:
one kind, the **source zip**. The url must be http(s) and its path must
end `.zip` — there is no second transport and no wire pair:

```jsonc
{
  "deps": {
    "flow": { "url": "https://example.com/flow.zip" }
  }
}
```

- **One descriptor, one source**: `path` or `url`, never both, never
  neither — a path-targeted manifest error either way. The url itself
  must be http(s). `dev-deps` stays `path`-only — a dev row is
  directory-time metadata for the declarer's own build, nothing to
  fetch.
- **The manifest row carries no pin.** A `sha256` key is not part of
  the descriptor grammar — the one grammar refuses it on every lane (a
  packed manifest included), naming the fix: ``deps.flow: 'sha256'
  retired — pins live in rut.lock (run `rut install`)``. Pins live in
  the walk root's **`rut.lock`** ([`rut install`](cli.md) writes it),
  read fresh on every load.
- **The layer split.** The *call site* owns HOW bytes arrive — through
  the **depot seam** (`rut_driver::Depot`): `FileDepot::at(&mut fs,
  &rut_home_key()?)` is the global dep store, `MemDepot` the closed world a
  test or an offline host primes; the walk never downloads (the
  install-first law — a store miss is the loud `rut install` recipe),
  and the WIRE itself is install's own machinery
  (`rut_native::HttpRemote` — cache-first), invisible to the driver.
  The *walk* owns WHAT the bytes are declared to be: the pin is **lock
  law** — the closure's url rows are collected at the root, gated
  against `rut.lock` before the depot read (an unpinned url is refused
  before the wire), and the depot's **vouching read**
  (`entry(name, sha, url)`) checks the entry's metadata against the
  lock's pin on **every** load — store hit, vendored map, test
  fixture. A check the call site performs would be a check the call
  site could skip; only the mount point holds both the pin and the
  bytes, so only the mount point can enforce it.
- **Url deps are leaves.** The `deps` walk never follows them: one
  fetch brings the whole closure, because **packed artifacts stay
  closed** — every dep the manifest inside declares rides embedded as a
  source tree under `deps/<name>@<fp16>/`, and an artifact that does not
  satisfy one is refused at the mount door. `rut install` never walks
  into a fetched zip: the lock keeps direct rows only. A url row inside
  an already-packed source zip is inert metadata; loading it never fetches.
- **The lock is the pin lane.** A url the lock has no row for refuses
  at the mount door, naming the fix: ``dep `flow` (https://…) is not
  pinned — rut.lock has no row for it: run `rut install` ``; fetched
  bytes that break the lock's pin refuse too — ``dep `flow` — sha256
  pin mismatch for <url>: rut.lock pins <sha>, the fetched bytes hash
  to <sha>``. Lock rows have one package identity: the manifest dep key
  equals the lock row's `pkg` equals the source zip's package name, and
  one url has one package name in a closure — a mismatch refuses naming
  the url and both names (`rut.lock: row for <url> names package ... but
  the manifest declares ...`; `--locked` reports a `~` drift row), and
  two dep keys naming one url refuse (`url \`...\` is named by two dep
  keys ... — one url has one package name`). A genuinely absent
  `rut.lock` is empty; a present but unreadable, directory,
  dangling-symlink, non-UTF-8, or malformed lock is a loud exit-2
  refusal naming the lock path on every lane, never "no lock". Lock JSONC
  refuses duplicate object keys at the second key span as well as
  duplicate URLs. Reproducibility is the pair's law: **same manifest +
  same `rut.lock` ⇒ identical resolved world** — the lock pins are
  what make packs reproducible, and `--locked` verifies the pair
  before anything runs.
- The CLI lane: **the install-first law** — `rut run`/`rut pack` never
  download. They read the global dep store cache-only
  (`$RUT_HOME/deps/<name>@<sha256[:16]>/`; `RUT_HOME` overrides,
  `~/.rut` the default; a hit never touches the network), a missing
  dep is one aggregated refusal naming `rut install`, and a pin
  refusal evicts the poisoned store dir so the next `install` heals.
  `rut install <dir>` resolves + fetches + publishes into the store +
  writes the lock (`--locked` verifies without writing, never fetches an
  unpinned URL (`+` drift before depot/wire access), re-warms a cold
  store only from pinned URLs — the CI lane); a byte-identical lock
  (including the empty-deps lock) prints `rut.lock unchanged (N rows, no
  drift)` and is not rewritten ([The rut CLI](cli.md)).

### Registry version dependencies

A manifest may name one registry origin and request packages by
`version` descriptor:

```jsonc
{
  "name": "app",
  "registry": "https://registry.example",
  "deps": {
    "json": { "version": "1.2" }
  }
}
```

The request forms are exact `x.y.z`, `x.y`, `x`, or `latest`; plain
`rut install` resolves the alias through the public registry metadata
API, checks the canonical exact-version URL belongs to the declared
origin, downloads that URL, verifies the metadata digest against the
bytes, and pins `{ pkg, version, url, sha256 }` in lock version 2.
`rut install --locked` maps the request to a satisfying locked row by
package + registry origin + exact version without metadata requests,
never fetches an unpinned URL, refuses a lock row whose `pkg` disagrees
with the manifest dep key, and refuses a manifest bump outside the pin.
Direct `url` and local `path` rows follow the same source/descriptor
law. `rut run`/`rut pack` use only the local depot and lock; a packed
source zip turns registry rows into `path` rows and removes the top-level
`registry` — no registry reachability travels in a published zip. See
[Package registry and consumption](registry.md).

**What a url row delivers** is the engine's instantiation law, read
from the source-zip side. A source zip delivers by compiling: the
consumer's toolchain compiles the embedded trees in its own closure, so
generics monomorphize from source — every shape the consumer spells
works, with current toolchain semantics throughout. Host surfaces,
concrete-struct libs, and generic owners all deliver the same way,
because the source is there: a generic body is a template the owner
typechecks once, and a consumer's specialization is lowered from that
template into the program once per instantiation; the Linker keeps one
body per key program-wide ([the compilation model](compilation-model.md)).
The zip is closed: every dep its manifest
declares rides embedded, so an `sse` zip carries its `http` tree
inside — the ordinary closure law, nothing to supply at the consumer's
side.

## Semantics

| table | who supplies it | transitive? | missing behavior |
|---|---|---|---|
| `deps` | the declarer's own graph | yes — walked recursively | mount error |
| `dev-deps` | the pkg's own self-build | root only — never walked for a dep | n/a (they exist to be there) |

The tables decide mounting; what a mounted head lets its consumer
*name* is the declaration-scoped law of
[Nameability](#nameability) below.

## The mount law — three passes

All loader-owned; the run stays I/O-free.

1. **The `deps` walk.** One package graph: recursive, name order,
   rooted key identity (`Key`), one cycle test before any claim
   skip, name-mismatch error. A cyclic path dependency (self `path: "."`,
   absolute mutual, or relative mutual) refuses with `path dependency
   cycle: \`a\` -> \`b\` -> \`a\``; a plain-path dep whose key/name is
   already claimed by a different directory refuses with `package name
   conflict: \`corelib\` is claimed by \`app\` (path …/corelib_b) and
   \`helper\` (path …/corelib_a) — one program has one package per name;
   use distinct dep keys or content-addressed identity dirs`. Content-
   addressed identity dirs (`<name>@<fp16>`) and url/registry rows
   coexist by identity (exact dedup for identical identity), while a bare
   import under several identities of one name reports the compile-time
   ambiguity. A dep mounted from a url brings its whole closure with it:
   the store's extracted tree mounts as an ordinary directory package
   ([source packages and the source zip](source-zip.md),
   [Coexistence](#coexistence)). The dev pass uses the same graph rules.
2. **The dev pass — root only.** The program root's `dev-deps` mount
   exactly like `deps`. A dep's dev table is **never** walked — a
   consumer's world never contains another package's dev table.
   Offering a package to someone else's program
   (`rut_native::dir_pkgs`, or `.pkg(..)` by hand) is the same law:
   it walks no dev-deps.
3. **Compile.** Every mounted module compiles into the one program —
   sources compile in
   dependency post-order, and the walk's yield is the whole program.
   There is no presence-gated append and no splice lane: nothing
   changes shape after the walk.

## Nameability

The passes above decide what **mounts**; a separate, declaration-scoped
law decides what a source may **name**. Mounting stays transitive —
A's `deps` still pull B into the closure, and A still compiles against
B's mounted rows — but nameability belongs to the consumer's own
manifest: a package may import exactly the names it declares itself,

```text
deps ∪ (dev-deps, only when the package is the program root) ∪ builtin
```

— and there is no ambient tier. `builtin` is a **virtual dep** — a
reserved bare name: every package references it and no row declares
it. The head names the engine's own tree (the driver's embedded
`builtin`, or a byte-identical copy); a package staged under that name
whose bytes differ is refused when the world composes, and — mounted
straight into the compiler — is not the prelude: the head refuses it;
every other head must be the consumer's own declaration. Over-declaring stays legal — the law bounds uses by
declarations, never declarations by uses — so a row naming a head the
source never spells is inert.

The dedicated diagnostic fires only when a head is loaded/declared in
the program but UNDECLARED by the consumer — an unloaded head keeps the
bare miss:

```text
cannot resolve `nosuch` — no package of that name is loaded; declare it in your `rut.jsonc` `deps`
```

The declaration diagnostic names the declare edge — who brought the head
in — and the fix, in two renderings:

- **The walked edge** (the consumer mounts through the dep walk, an
  embedded dep tree, or a dev row — there is a `declared_by` edge to
  name): the declarer and the jsonc row to add:

  ```text
  cannot resolve `b` — `b` is in this program (declared by `a`) but `app` does not declare it; add "b": { "path": ".." } to `app`'s `rut.jsonc` `deps`
  ```

- **The host edge** (a hand offer — no declare edge exists): the
  "offered by the host" clause, and a fix that names the
  manifest-builder doors, never a file:

  ```text
  cannot resolve `b` — `b` is in this program (offered by the host) but `c` does not declare it; declare it in the pkg's manifest — `Manifest::lib("c", &["b"])` or a `"deps"` row through `parse_manifest(..)`
  ```

The closure check reads every mounted source's uses at every depth, so
the law is per-package, not root-only: a dep naming a head it never
declared gets the same undeclared diagnostic with that dep as the
consumer. dev-deps follow the same root-only law as their mount pass —
the program root may name its dev-deps; a dep naming the root's dev-dep
is the same undeclared diagnostic.

Heads are one axis of nameability; the **file** is the other. A head
must be declared by the package's manifest, and a leaf must be bound
by the *file* that spells it: an import binds its own file — every file
of a multi-file package writes its own imports, and no ambient tier
backfills a leaf a file never spelled (the engine's ambient names are
the only ambient set). Validation is total and lands at the edge's line:
a leaf that binds nothing there is a hard error — a private row of the
target says `` `helper` is not exported by `pkga` — mark it `export`
there ``, a leaf the target's source never declares states the bare
law — and a leaf name spelled twice in one file errors at the second
spelling (the name is the rule, never the package). `export async function`
crosses like any `export function` — the consumer's call answers
`Future<answer>`; the generic shape crosses too, as a template the
owner typechecked once, specialized where the consumer's body asks for
it. Cross-package visibility is static: an `export`/`export(pkg)` item
crosses by its item tier, while a member crosses a package boundary only
when it is spelled `public` (`public(pkg)` and private members refuse
naming the declaring package). A module `const` crosses a package
boundary only when its type is `float64` and its value is a float; every
other const is package-local and refuses with the float64 exception sentence
(bind it inside its package or expose it through a function). The full
leaf law, with every diagnostic, is
[Uses](modules-and-visibility.md).

Embedders and hand-mounted worlds are lawed by the same declaration
table — no separate embedder switch exists. The table rides what every
mount answers: the pkg's own parsed manifest (the structural form every
producer stamps — a `rut.jsonc` the dep walk read, an embedded dep
tree's manifest, a builder's hand stamp) declares the heads, and
the pkg's walked file modules carry the leaves. The doors:
`parse_manifest` for an embedded jsonc, `Manifest::lib(name, &[heads])`
for an ad-hoc surface ([embedding](embedding.md)). The wasm playground
stamps the same shape, defaulting the program's declaration host-side
to the offered lib names.

## Coexistence

A dep mounted from a source zip carries its **content identity** —
`name@<16 hex>`, the first 16 hex chars of the sha256 over the group's
own source set: the rewritten `rut.jsonc` and every file under its
`src/` shell (path-framed, path-sorted). Every mounted package carries
the fingerprint of its files — its mount key (`rut_compiler::Spec`: the
minimal name + fingerprint key the package model constructs and validates
from the identity string) — whichever mount lane it rode.
Same source ⇒ same identity, and
the same identity mounts once (exact dedup); two identities of one
name mount side by side — two builds of `util` in one program without
colliding. `@` sits outside the `[a-zA-Z0-9_]+` name alphabet, so an
identity can never collide with a bare package name
([source packages and the source zip](source-zip.md)).

A bare import stays exact while one identity spells the name;
under several, it refuses naming them all (the emitted message):

```text
cannot resolve `util` — 2 identities of that name are loaded (`util@0123…`, `util@4567…`);
a bare import head is ambiguous under coexistence — load one of them under its bare name, or
declare the dep row your consumer reaches it through
```

— mount the one you mean through your own `deps` row under its bare name
([source packages and the source zip](source-zip.md)).

## Interplay

- **Dev-deps are invisible to packed consumers.** A packed package
  carries its closure; a consumer packing *their* app never pulls the
  package's dev table (pass 2 is root-only), so dev-only convenience
  packages cannot leak into consumer worlds
  ([source packages and the source zip](source-zip.md)).
- **Declared conformance travels on the exports.** A consumer's own
  types implement json's interfaces by naming them on their own heads;
  a used type's exported `implement` rows cross with the exports, so the
  consumer's boundary can read a declared conformance whether the
  interface came from a path row or a packed source zip. A package-local
  (`public(pkg)` member) conformance does not cross.
- **The LSP is advisory.** The language server embeds the repo
  packages' sources, never parses manifests, indexes every dep it can
  reach (any depth, the root's dev-deps too), and completes heads the
  compiler's undeclared-head diagnostic would refuse for an undeclaring
  consumer — it runs no declaration-scoped filter and raises no
  undeclared-head error. Recorded as accepted: the LSP is advisory; the
  compiler is the law.

## Consuming a repo package

```jsonc
// an app that wants sse's whole surface
{
  "name": "app",
  "registry": "https://registry.example",
  "deps": {
    "sse": { "version": "1.2" }
  }
}
```

A direct `url` row to a source zip remains supported for custom
artifacts and historical pins; the registry `version` descriptor is the
per-package release consumption lane ([Package registry and
consumption](registry.md)).

One row is the whole story: the zip is closed, and sse's own
`http` dep rides inside it as an embedded tree, so the event-stream
surface resolves wherever sse travels. The
same shape works with `path` rows into your own tree; the walk
pulls the declared table transitively either way ([source packages and
the source zip](source-zip.md)).
