# Module bundles

`rut pack mod/ --mode bin` reads a module directory and emits **one
file** — `mod.rutbundle` — a zip archive carrying the module in one of
two root kinds, routed by the manifest's `type` key: a **lib** pkg
packs **compiled** (the root's `mod.rutc` binary, its scope ledger,
and each dependency as a group under `deps/<name>@<fp16>/`), and a
`type = "host"` pkg packs as a **decl** root (its `.d.rut` surface
rides as source; single-package). A bundle is the same contract as the
directory it was packed from, in one file: the loader mounts it
exactly like the directory, and the two compile to identical programs.

That is the **compiled wire** — one of two transport kinds a url dep
(or `rut pack`) can name. The second is the **source zip** (`.zip`),
the directory grammar packed for travel: manifest + `src/` + the
closure embedded as source. It compiles with the **consumer's**
toolchain, so it never goes stale the way compiled IR does — which is
why the book recommends the zip as the publication lane
([the source zip](#the-source-zip--the-source-transport)); the
`.rutbundle` stays the compiled-delivery lane, and its wire is ONE
number — a bundle this toolchain did not pack refuses at the door
([the wire version](#the-wire-version)).

## Layout rules

- **The archive root carries only the root's own files** — `rut.jsonc`,
  `rut.scopes`, `mod.rutc`, the root's declaration entry (and its rows
  when the pkg has mod children). Every dep
  group rides one level down, at `deps/<name>@<fp16>/…` keyed by the
  group's **content identity**. No metadata entries; nothing else at
  the root. Unknown extra entries are ignored by loaders (forward
  compatibility) — except in a decl bundle, where a group entry, a
  root `.rutc`, or a ledger is a contradiction and refuses (see [the
  decl root](#the-decl-root-host)).
- **Entry names are canonical** — `mod.rutc`, `mod.d.rut`, `mod.rut`,
  `rut.mods` at both levels. The archive is name-free: whatever a
  directory grammar spelled (`<pkg>.rutc`, a custom `entry.type`
  surface), the wire spelling is the canonical one. The `src/` shell is
  directory grammar too — it never rides the wire; the archive's flat
  canonical entries ARE the module tree, whatever directories the
  package was authored under.
- The manifest's `name` is the package name the bundle answers to — a
  bare `[a-zA-Z0-9_]+` name, the same law as directory manifests. A
  group's manifest `name` must equal its dirname's name half (the
  identity's `name@`).
- No entry reaches outside the archive: there is no outside — a
  bundle's sources compile from the archive's own bytes alone.

## The compiled root (lib)

```text
rut.jsonc                the directory's manifest + the wire rows stamped at the
                           pack door ("format": "rutbundle", "format_version": 13)
rut.scopes               the pack-time scope ledger — one `<scope> = "<identity>"`
                           row per linked module, ascending by scope; every row
                           spells name@<16 hex> (the group identities; the loader
                           maps the self-row and engine rows to their bare mounts)
mod.rutc                 the root's compiled binary — bodies + surface
mod.d.rut                the root's DECLARATION ENTRY — GENERATED from the
                           validated surface at pack (the .d.ts pattern);
                           omitted under --strip
rut.mods                 the root's module rows, when it has mod children
deps/<name>@<fp16>/      one directory per dep group, keyed by the group's
                           CONTENT IDENTITY — fp16 is the first 16 hex chars of
                           the sha256 over the group's own rode source set
                           (rut.jsonc + mod.rut + mod.d.rut + rut.mods, fixed
                           order, absent files skipped) — the WIRE flavor
                           (the source zip's tree flavor is a different
                           input set; the two never cross-compare); same
                           source ⇒ same dirname, two identities of one
                           name coexist side by side
deps/<name>@<fp16>/rut.jsonc   the group's manifest, byte-for-byte
deps/<name>@<fp16>/mod.rutc    a compiled group (the ordinary case: a source
                           body the graph linked) — bodies + surface, the
                           linking truth; the binary carries the closure's
                           instantiations in its ledger AND its generic
                           bodies as templates (instantiation-independent
                           bodies)
deps/<name>@<fp16>/mod.d.rut   the group's ONE declaration entry — GENERATED
                           for a compiled group (rendered from the validated
                           surface)
deps/<name>@<fp16>/rut.mods    its module rows, when it has mod children
deps/<name>@<fp16>/…           a host pkg (or a declared dep whose unit did
                           not link) → its root declaration surface plus
                           its tree's rows envelope: no binary, the
                           source is the interface
```

- The **declaration entry is universal** (wire 13): every published
  group carries exactly ONE `mod.d.rut`. For a compiled group it is
  GENERATED — rendered from the validated surface, canonically
  ordered, and round-trip gated at pack (the emitted text must parse
  back clean and re-state the same surface — the generation
  invariant). Never hand-maintained, so it cannot drift from what
  links. This is the TypeScript `.d.ts` pattern: ship the declaration
  beside the compiled code, generate it from the thing that links, and
  let the runtime ignore it — the loader never reads a compiled
  group's entry. `--strip` OMITS the entry: its plaintext would leak
  the very names the binary mangles (the sidecar restores them
  privately).
- The **`.rutc` binaries are the linking truth**: bodies plus the
  surface on the wire ([module binary and
  verification](module-binary.md)). A consumer binds a compiled group's
  exports from the binary alone — nothing is rebuilt from `.d.rut`
  text. The `.d.rut` files ride for humans and tooling.
- The **scope ledger** names the pack-time scope of every linked module
  in the closure (engine mounts included), and every row spells the
  owner's content identity. A decoded program's ids spell its pack-time
  scopes; the loader resolves each through the ledger to the module to
  ensure and rebases the ids onto its own numbering — pack-time and
  load-time numbering never have to agree. A reference with no ledger
  row is refused.
- **The module rows are a body tree's wire form, lib and host alike**
  (`rut.mods` — `deps/<ident>/rut.mods` for a group): one JSON object,
  mod path → source text, `""` = the root module (a host tree's root
  row IS its `.d.rut` surface, verbatim), one row per mounted child.
  The entry is present IFF the package has mod children — a flat
  package writes none (byte-identical pack, the freshness gate proves
  it) and loads as its single module; a carried-but-undeclared row
  refuses. (Wire 13: the grammar's inline `mod NAME { .. }` form is
  GONE — one mod grammar, both modes — so a host tree's structure
  lives in the rows, never in the grammar.) A directory whose manifest
  spells the repealed
  `entry.lib`/`entry.libs` keys refuses loudly at the manifest walk —
  and a packed manifest parses through the same strict grammar, so the
  repeal holds on every lane.
- **Group kinds are the packer's one decision**: a source body rides
  compiled iff the graph linked it; a host body (or a declared dep
  whose unit did not link) rides its root declaration surface plus its
  tree's rows envelope. Refuse, never guess: the packer calls the
  graph's own
  classifier, there is no second implementation.
- **Generics ride compiled — instantiation independence (the
  separate-compilation contract)**: instantiation
  is owned by the declaring package, and the pack walk seeds each
  generic dep with the instantiations its consumers spell — the
  binary's instantiation ledger names every `(owner, decl, arguments)`
  row the closure compiled. A compiled pkg whose surface exports an
  OPEN generic surface (generic fns, generic type exports, generic
  methods) ALSO carries the generic BODIES as templates inside the
  binary (the wire's templates section): every exported generic
  decl compiles once against `#<param>` placeholder rows at pack time,
  and a consumer-spelled shape the ledger misses monomorphizes from
  the template at link — one row program-wide, owner-anchored,
  indistinguishable from a pack-time one, nothing persisted. **A
  published bundle never carries source**: the ledger is the fast
  path, the templates the only other lane, and a request missing both
  is a torn or doctored bundle — the mount refuses loudly (`pouch`
  owns an open generic surface but its binary carries no template
  bodies — corrupt or doctored, re-pack the directory), never
  mislinks. `--strip` is legal with a generic surface
  unconditionally: a successful pack's templates cover by
  construction.
- **The root must compile** — a root that produces no compiled program
  is refused: `pack: <pkg> produced no compiled program — a host pkg
  (a `.d.rut` surface with no body) cannot be a bundle root; pack a
  source pkg instead`.

## The decl root (host)

A `type = "host"` pkg's root IS its declaration surface, so a host
bundle is the manifest plus that surface — single-package, no ledger,
no groups, nothing to decode:

```text
rut.jsonc                the directory's manifest + the wire rows stamped at the
                           pack door; "format": "rutbundle", "format_version": 13
mod.d.rut                the root surface, VERBATIM — file-form edges, the
                           directory's own bytes, whatever the directory
                           grammar spelled
rut.mods                 the tree's rows envelope, when the surface declares
                           children — "" = the root surface, one row per child
```

The root rides at the canonical `mod.d.rut` name. The mod tree lives
in the ROWS now (wire 13): a `pub mod net;` edge in the root surface
stays a file-form declaration — the child's own text rides the rows
envelope, path-keyed, verbatim (comments and authored signatures
survive byte-for-byte). Structure lives in the rows, never in the
grammar — the inline `mod NAME { .. }` form is gone from the grammar
entirely (one mod grammar, both modes). The generation invariant
gates the pack: the serialized envelope must mount and lower to the
same path-qualified rows the file-tree form did. A FLAT host pkg keeps
the two-entry shape (no rows envelope). Older wires refuse at the
door — re-pack.

`rut pack <host-dir>` works (the surface verifies by parsing and
lowering once — the exact lane a mount runs — then the tree rides),
`--strip` refuses on a host root (`no symbols to strip` — no programs,
no sidecar), and `rut run <host.rutbundle>` refuses with intent: a
host bundle carries a declaration surface — nothing to run; bind its
rows from the embedder ([host fns](host-fns.md)). The mount is the
same lane a host group rides inside a compiled bundle: the envelope
lowers into the pkg's host rows.

## The manifest — `rut.jsonc`

First entry in the zip; JSONC (the directory grammar: `//` and `/* */`
comments and trailing commas are legal); the same manifest grammar the
directory form uses — the directory's own text PLUS the wire rows the
pack door stamps in, which is what makes any directory pack unchanged
without hand-editing:

```jsonc
{
  // the bundle wire — 13, always; the manifest's `type` routes the
  // root kind (the module-binary version is a different constant).
  // The pair is legal-optional on the ONE grammar: `rut pack --mode
  // bin` stamps it into the packed manifest at the pack door, and the
  // bundle reader gates on it (a directory manifest carrying it is
  // unusual but harmless and legal)
  "format": "rutbundle",
  "format_version": 13,
  // the package this bundle answers to
  "name": "plugin",

  // the whole dep closure rides the archive, as groups under
  // deps/<name>@<fp16>/ — this manifest is the closure's map
  "deps": {
    "server": { "path": "../server" }
  }
}
```

ONE grammar, every lane: the directory door, the bundle reader, the
zip boundary — the same value laws everywhere, no compat parameter,
nothing grandfathered. The wire pair above is legal-optional
EVERYWHERE: the packer stamps it, the reader gates on it, and a
directory manifest carrying it is legal. The retired keys — `consts`,
`entry.lib`/`entry.libs`, `sha256`, `peer-deps`, `inline`, … — refuse
loudly on every lane, each error naming the fix; the surface `pub const`
is the one constants spelling.

The rest of the manifest grammar — the dep tables, `dev-deps`,
`style`, and the strict-keys law — is defined in [Project structure
and rut.jsonc](project-structure.md); the dependency semantics are
[Dependency kinds](dependency-kinds.md).

## Url deps — bundles by reference

A consumer may mount a package by url instead of vendoring it — the
url names the artifact kind, and each kind has its own lane:

```jsonc
{
  "deps": {
    "server": { "url": "https://example.com/server.rutbundle" },  // the compiled wire
    "util":   { "url": "https://example.com/util.zip" }           // the source transport
  }
}
```

The pin lives beside the manifest, in the walk root's `rut.lock`
(`rut install` writes it — [the rut CLI](cli.md)): the manifest row
names the url, the lock pins its bytes. The url's kind routes the
mount: a `.zip` url dep mounts the store's extracted tree —
`<deps>/<name>@<sha16>/unpack/`, the exact address `rut install`
published — as an ordinary directory package ([Loading](loading.md));
a `.rutbundle` url dep runs the bundle mount below. Both are
**closed**: the walk never follows a dep's own url rows, and the lock
keeps direct rows only.

The compiled lane, in detail: the walk never fetches — the
pinned entry rides the depot seam (`Depot::entry(name, sha, url)`;
`rut install` fills it), and the depot's **vouching read** is the pin
law: the url must have a lock row, and the entry's metadata must
vouch that pin, on every load, or the mount records a miss — a
bin-mode pack refuses naming the dep, the url, and the fix (run
`rut install`), a source pack carries the row on
`Packed::missing`. The mounted bytes then run the same
container/layout/name checks. The url dep mounts as a
**leaf**: its bundle brings the whole closure (every declared dep
satisfied by an in-archive group — the closure law is unchanged, and a
url row inside a packed bundle is inert metadata; loading a bundle
never fetches).

Because the manifest rides byte-for-byte, url rows carry into a
consumer's own `rut pack` output, satisfied by the groups the archive
carries:
the archive's groups re-encode from the consumer run's units (one
`.rutc` path) or copy their file sets under the new identity prefixes,
and the same manifest + lock still pack byte-identically. The pack
refuses, loudly and named, the cases that would emit a bundle the
loader must reject: an archive source group still declaring `dev-deps`
directories (vendor the dep), a compiled group the consumer's closure
never uses (it cannot ride unpackaged), and a declared dep that did
not ride.

## The wire version

`format_version` is 13 — the one bundle wire, both root kinds; the
manifest's `type` routes lib-compiled vs host-decl. Anything else
refuses **before reading anything else** — refuse, never guess, and
there is no old lane to fall back to: `this toolchain reads bundle
format_version 13 only (found {v}) — re-pack the directory`. Stale
bytes never load back — the pack is deterministic, so a re-pack
reproduces today's bundle byte-for-byte.

Every file in the two layouts is part of the package: a bundle that
dropped a declared child module would load partial — semantically
wrong, so the closure law is checked at the mount. Compilation is the
contract, no exceptions — the generic bodies ride INSIDE the
binary as templates (instantiation independence, above), so
consumer-spelled
shapes stay servable and a published bundle never carries source.
This version-unstability is exactly why source sharing over the wire
moved to the source zip ([below](#the-source-zip--the-source-transport)):
a `.rutbundle`'s IR is not stable across rut toolchains — a fresh
toolchain compiles from source, never from old IR.

**The groups mirror the manifest.** The archive root is the root's own
files; every dep rides at `deps/<name>@<fp16>/` — the dirname IS the
content identity, fingerprinted over the group's own rode source set,
and the reader recomputes the fingerprint and refuses a mismatch (a
doctored or stale dirname). Same source ⇒ same dirname, so a repack of
an unchanged group lands at the same directory and the two identities
of one name coexist side by side (the packer exact-dedups one
identity's file set — two groups stage to one identity only when their
bytes are equal).

**The ledger namespaces per archive.** Each archive's scope rows shift
into a fresh numeric range of the consuming run's world (boot passes
through), and its binaries rebase with that same map **before**
mounting — so two independently packed bundles can share one world
without their pack-time numberings ever arguing. First-mount-wins
still decides which body a shared group name keeps, and a group's
ledger row must still be the scope its own binary carries (refuse,
never guess — that check is per archive). The CDN lane below is the
reason this exists: per-package bundles are packed independently, each
numbering its own closure.

## The source zip — the source transport

The `.zip` source archive is the directory grammar packed for travel —
the SOURCE counterpart of the compiled wire above, and the book's
recommendation for publication. A source zip is a package directory
with every dep embedded:

```text
rut.jsonc                the manifest, REWRITTEN for publication (below)
src/…                    the module tree, exactly as authored
deps/<name>@<fp16>/      every dep embedded — a SOURCE dep (a `path` row
                           or a `.zip` url row) as its own tree
                           (`rut.jsonc` + `src/…`), a COMPILED dep (a
                           `.rutbundle` url row) as its `.rutbundle`
                           file verbatim
README, LICENSE, …       inert files at a package root — nothing reads
                           them; hand-made zips may carry them
```

**The published manifest.** Every `[deps]` row's descriptor becomes
`{ "path": "deps/<name>@<fp16>" }` — the `url` fields and the external
`path` values drop (everything embeds), the row keys stay, and every
comment outside the replaced descriptor blocks rides. A source zip's
manifest does not claim the compiled wire: the directory grammar
retired the `format`/`format_version` pair (a manifest spelling it
refuses at the strict parse before the pack), and the rewrite's
line-wise strip still removes any stray pair. The surgery is textual
and comment-aware, and the result is re-parsed and gated against the
original — any drift refuses at pack (`normalize the manifest's dep
rows and re-pack`).

**The identity is the TREE flavor.** A dep dirname's `name@<fp16>` is
the first 16 lowercase hex of sha256 over that package's own
**rewritten** manifest and its `src/**.rut` sources (path-framed,
path-sorted) — the tree flavor. The wire flavor above fingerprints the
four canonical ride files instead; same width, same
`name@<16 hex>` shape, and the two NEVER cross-compare. Same source ⇒
same dirname, and two identities of one name coexist side by side —
different versions of one package travel in one closure.

**The grammar is enforced at both doors.** Exactly one `rut.jsonc`, at
a package root (the archive root or `deps/<identity>/`); rut code ONLY
under a `src/` shell — a `.rut` entry outside one refuses
(``rut code rides only under a `src/` shell``); a `.rutbundle` only as
a dep's IR file; no absolute paths, no `..`, no dot components
(zip-slip-guarded). `rut pack --mode source` runs the same gates on
the tree it packs: a `.rut` outside `src/` refuses, and an undeclared
`.rut` under `src/` refuses (``nothing declares this module``).

**Deterministic.** STORE entries, fixed order, the DOS epoch — the
bundle writer's knobs, shared: same input ⇒ byte-identical zip, so
published zips are cacheable and pin-stable (`rut.lock` pins their
sha256 exactly like a bundle's).

**Why the book recommends the zip.** A source zip compiles with the
CONSUMER's toolchain, so it never goes stale the way compiled IR does:
a `.rutbundle`'s IR is version-unstable across rut toolchains (readable
only by the toolchain generation that packed it —
[the wire version](#the-wire-version) — a zip keeps a package
publishable across engine releases without re-publishing). The zip is
also the whole-closure lane: a consumer's
`rut install` fetches it once, and every dep rides inside.

## The `bundle` module

The container codec, the `rut.jsonc` grammar, the source file-set
collector, and the reader (both root kinds) live in the driver's
`rut_driver::bundle` module — **pure and in-memory**. The filesystem
reads ride the driver's `Fs` seam: `rut_native::Disk` is the real
filesystem's medium (the CLI, native hosts); an in-memory map serves
tests and wasm hosts. The packer lives beside it — the directory's ONE
door, `rut_driver::Packer::builder(&fs, &depot)..build().pack(dir)`:
the manifest gates, the closure walk (url rows resolve through the
`Depot` — a miss is recorded, a partial but coherent program whose
ledger rides `Packed::missing`; the compiled lane refuses on it with
the `rut install` recipe), the compile, and the emission
all live in the driver; it returns the packed bytes (`Packed::bytes()`
plus the strip sidecar). Writing the
output file stays with the caller. Loading a bundle into a run goes
through `rut_driver::Bundle::parse(&bytes)` — the decode-once handle
over the parsed `rut_driver::bundle::Bundle` and its
`rut_driver::bundle::Layout` — the compiled root and its ledger +
groups, or the decl root and its surface.

## Deterministic packing

Same directory + same toolchain ⇒ byte-identical `.rutbundle`:

- fixed entry order — `rut.jsonc` first, then the scope ledger, the
  root's binary, then the root's generated declaration entry (plus its
  module rows when it has mod children), then dep groups
  in identity order (one group per distinct identity);
- fixed (zeroed) timestamps;
- STORE (no compression) — determinism over size.

This is the module binary's determinism law extended one level up
([Module binary and verification](module-binary.md)): bundles are
content-cacheable, and two builds of the same module diff to nothing.

## Stripping — the private sidecar

`rut pack <dir> --strip` emits the bundle as above **plus a private
symbol table** at the sibling path `<out-without-ext>.rutsym`. Every
renameable name in the `.rutc` binaries mangles to `%N` and every
function's span/position tables leave — the sidecar carries exactly
what left, so supplying it at load restores real names and line/col
for stack-trace symbolication. The sidecar is never an entry inside
the archive. It needs a fully-compiled closure (a source group that
could bind a compiled group's surface is a pointed refusal); without
`--strip`, packing is unchanged. The whole law lives in [Symbol
stripping and `.rutsym` sidecars](symbol-stripping.md). `run` accepts
`--symbols <file.rutsym>` against a compiled bundle
([The rut CLI](cli.md)).

**The declaration entry is the strip policy's other half (v1): a
stripped pack OMITS every compiled group's generated entry.** The
entry's plaintext would state the real names the binary just mangled —
shipping it would undo the strip. The editor degrades to the ladder's
floor (the object surface's own names-less rows); the sidecar restores
everything privately. Host groups are unchanged: their entry IS their
source, there is no binary to mangle, and a host root refuses `--strip`
outright.

## Checks on load

Every check runs at load time, before compilation and linking — a bad
bundle never executes. The order is the law: container, then manifest
and version, then every group's decode, then the mount.

| check | rule on mismatch |
|---|---|
| zip entry CRC-32 | refuse — corrupt bundle (names the entry) |
| `rut.jsonc` present, `"format": "rutbundle"` | refuse — not a rut bundle |
| `format_version` exactly 13 | anything else refuses — `this toolchain reads bundle format_version 13 only (found {v}) — re-pack the directory` |
| a host root carrying a root `mod.rutc` | refuse — a host bundle's root is its surface, not a compiled unit |
| a host root carrying a `rut.scopes` ledger or any group entry | refuse — a host bundle is its surface, single-package |
| a compiled root without its `rut.scopes` ledger, or a ledger row that is not a content identity (`name@<16 hex>`) | refuse — a corrupt compiled bundle |
| an entry under a top-level prefix other than `deps/` | refuse — the archive root carries only the root's own files; dep groups ride at `deps/<name>@<fp16>/` |
| a `deps/` group directory whose name is not a content identity | refuse — expected `<name>@<16 hex>` |
| a group's manifest `name` disagreeing with its dirname's name half | refuse — names both |
| a group dirname's fingerprint disagreeing with the hash of its rode source set | refuse — the dirname and the content disagree |
| `mod.rutc` decode (root and groups): version, tables, surface ids | refuse — names the entry and the cause |
| a compiled group's ledger row agrees with its binary's own scope | refuse — corrupt or doctored |
| a riding source entry that fails to read or decode (UTF-8) | refuse — names the entry; a bad archive never reaches the run |
| every declared dep satisfied by a group (compiled roots) | refuse — names the missing group |

## The std tree on a CDN — the per-package delivery

The std tree (`rut/`) ships as **committed** per-package source zips
at `dist/std/<pkg>.zip` — one zip per std package a `deps` row can
spell. Only the current cut is committed (the `dist/std/` working
mirror plus the latest `dist/std-vNN/` envelope); old tags serve their
own immutable commits, and this toolchain refuses their bytes.
jsDelivr's gh lane serves repo files at a ref, so the artifacts ARE
the delivery and the publish act is a git tag (the tag push and
jsDelivr's propagation are the maintainer's manual step):

```jsonc
{
  "deps": {
    "http": {
      "url": "https://cdn.jsdelivr.net/gh/hpp2334/rut@<tag>/dist/std/http.zip"
    }
  }
}
```

`<tag>` is a placeholder — real urls live in the worked manifests, and
the real pins live in each project's committed `rut.lock` (the
in-repo examples' locks are the reference; anti-rot: docs never rot
pins). The laws:

- **Committed artifacts, immutable tags.** The zips are packed by
  `rut pack --mode source`'s lane (deterministic — same input ⇒
  byte-identical, so freshness is a pure equality gate). Tags advance
  (`std-vNN`) and are never re-pointed — jsDelivr caches aggressively.
- **What the source zip delivers — everything, current.** A zip
  compiles with the CONSUMER's toolchain, so the std set moves to
  zips as the primary lane: a pinned zip never goes stale the way
  compiled IR does, generics monomorphize at the consumer's link from
  the source itself (no templates needed), and every dep rides
  embedded — `json`'s zip carries its `strbuild` + `pouch` + `nmapset`
  trees inside, so its wrappers' `use` heads resolve wherever it
  travels (the ordinary closure law; zips are closed —
  [`install`](cli.md) never walks into one, the lock keeps direct rows
  only).
- **The compiled lane keeps serving.** The `.rutbundle` files stay
  for consumers of the compiled wire: **host surfaces** (decl
  bundles), **concrete-class libs** (`http`, `ink`, `strbuild` —
  methods cross on the surface's inherent rows), **and the generic
  owners** (`pouch`, `flow`, `nmapset`, `json`, `futures` —
  `Vec<Todo>`, `Flow<i32>`, `decode_json<T>` compile at the link from
  the templates). Instantiation is owner-anchored: a compiled owner
  carries the generic instantiations its own pack closure spelled in
  its ledger — and its generic BODIES as templates inside the binary
  (instantiation independence). The law binds this lane too: a pkg
  that owns an open generic surface but whose binary carries no
  template bodies refuses at the mount (corrupt or doctored — re-pack
  the directory). And every bundle is **closed** —
  a bundle-mounted json carries its `strbuild` + `pouch` + `nmapset`
  groups inside, so its wrappers' `use` heads resolve wherever it
  travels (the ordinary closure law).
- **Duplicate mounts are safe.** Two archives may carry the same group
  (`json`'s and `http`'s closures both carry `strbuild`): the same
  identity mounts once (exact dedup), two identities of one name
  coexist side by side, and the per-archive ledger namespacing keeps
  every binary's ids resolving through its own archive's rows. A bare
  `use` head under several identities of one name is the loud
  ambiguity ([Dependency kinds](dependency-kinds.md)) — pin one of
  them with your own `deps` row.

## Loading

A bundle is one more resolution source alongside the directory form —
same name resolution, same compile, same identity-keyed groups:

```rust
// from bytes (embedders, tests, wasm) — the pure container parse;
// the file read is the caller's (std::fs::read), the decode-once
// handle is the driver's
let bundle = rut_driver::Bundle::parse(&bytes)?;
```

After the offer, the package name resolves exactly as the directory form
does — with one difference: a compiled group's body is the decoded
program itself. The run assigns it a fresh scope, rebases its packed
ids through the ledger, and pushes it; source groups offer as sources
and compile exactly as a directory world. Then the normal
pipeline takes over ([Loading and the embed loop](loading.md)). Loose
directories and loose `.rut` files stay valid share layouts; the bundle
packages them, nothing requires it.

## CLI

```sh
rut pack <dir> [--mode source]      # the default: the source zip, <dir>.zip
rut pack <dir> --mode bin [-o <dir>.rutbundle] [--strip]   # the compiled wire
rut run <dir | mod.rutbundle> [--symbols <file.rutsym>]
```

The packed form and its directory compile to identical programs — pinned
by tests (the linked binaries are equal).
