# Embedding and native modules

The host is a Rust program. It walks the program's packages off disk (or
composes them by hand), builds **one frozen program**, binds native
function **bodies** to declared **host rows**, and drives rut offer
functions. One value flows end to end: **`Bundle` → `Session` →
`Compiled` → `Vm`**. Compiling and type-checking rut code never requires any Rust:
host rows are declared in rut source ([host functions](host-fns.md)), and the boot join proves every referenced native
member has a bound, signature-equal implementation before the first
instruction runs.

There is no load-time execution: composing and compiling check and
build the whole program; the host runs offer functions explicitly.

## Getting the crates

The engine ships as **git dependencies** — the crates are not on
crates.io. Name the repository once per crate, every crate on the
**same** `rev` (cargo then resolves them to one checkout):

```toml
[dependencies]
rut-driver = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-native = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-ir     = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-ast    = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-vm     = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
# the packages with host rows that the program uses — one crate per
# package, the same rev:
rut-ink  = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
rut-http = { git = "https://github.com/hpp2334/rut.git", rev = "<commit-hash>" }
```

`rut-native` is the walk and the world — everything with a filesystem
or a wire ([the program value vs the offer](#the-program-value-vs-the-offer)). A host
that mounts the walk's yield by hand (a wasm page, an in-memory test)
depends on the driver alone and skips it. The build needs the nightly this repo pins
(`rut-vm-threaded` uses incomplete features) — your project's
`rust-toolchain.toml` carries the pin. The package crates
(`rut-ink`, `rut-http` — the packages that declare host rows) are
git dependencies the same way; a pure-rut package (`flow`, `json`,
`sse`) has no crate — name it in your program's `rut.jsonc` `deps`
and the walk mounts it.

## The embed loop

```rust
// 1. The program (rut-driver): the directory's whole closure —
//    `[deps]` recursion, the rut.lock pins, the root-only dev pass —
//    packed by the packer over the two seams, then parsed back. Url
//    deps mount from the depot: a miss names `rut install`.
let fs = rut_native::Disk::new();
// the depot holds its fs EXCLUSIVELY (`&mut`), so a reader + a depot
// pass TWO instances (the stateless-media law: a second `Disk` IS
// the same medium)
let mut depot_fs = rut_native::Disk::new();
let depot = rut_driver::FileDepot::at(&mut depot_fs, &rut_native::rut_home()); // the global dep store — the home explicit
let program = rut_driver::Bundle::parse(
    rut_driver::Packer::builder(&fs, &depot)
    .build().pack("plugins/server")?.bytes())?;

// 2. The chain (rut-driver): the frozen program mounts as ONE value,
//    each package folds through its crate's door, the host bodies
//    ride the binding lane — and ONE terminal step compiles.
let compiled = rut_driver::Session::builder()
    .bundle(program)                                   // first-mount wins
    .package(rut_ink::pkg(|s| println!("{s}")))        // the package: zip + bodies
    .build()
    .compile()?;
if !compiled.graph.diags.is_empty() { /* render and exit */ }

// 3. Boot and drive — `Vm::builder()` is the only construction door.
let limits = rut_vm::interp::Limits {
    fuel: Some(1_000_000),
    heap_limit_bytes: Some(64 * 1024 * 1024),
};
let mut vm = rut_vm::interp::Vm::new_from_compiled(compiled)?
    .limits(limits)              // the budget is the caller's, not the run's
    .build()?;
let answer: i64 = vm.call("compute", (41,))?;
```

A hand-rolled pkg for your own host rows rides the same chain step
(the raw `register!` escape hatch on a bare registry — same machinery,
taking the dense `HostBindingId` from the plan — stays for hosts that
bind outside the chain). `Ret` and `Answer` — the read and write halves
of the typed boundary — are **sealed**: they are implemented inside
rut-vm only, and an embedder's own value crosses as `OpaqueRef` (the
handle, minted inline in a sync row's body) or as `Hosted<T>` (a
payload born off the VM thread, boxed at the poll of an async one —
[host futures](host-futures.md)):

```rust
let mut server = rut_vm::HostPkg::new("server");
rut_vm::pkg_fn!(server, ("index.rut", "emit"), (OpaqueRef, &str, &str) -> (),
    |vm: &mut rut_vm::interp::Vm, bus, topic, payload| -> Result<(), rut_vm::Trap> {
        // re-entrant rut calls are legal here (see "Native fn rules")
        Ok(())
    });

let compiled = rut_driver::Session::builder()
    /* ..bundles + hosts.. */
    .host(server.build())
    .build()
    .compile()?;
```

**Rows under a package's module tree register at their exact module
path.** A package may organize its host rows as a namespace
(`export * as net from "./net";` in `src/index.rut`, the rows in
`net/index.rut` — [project structure](project-structure.md)); the
locator is the structured pair `(module_path, leaf)` with the module
path under `src/` exactly as the module tree spells it
(`index.rut`, `net/index.rut`, `stream/index.rut`) — never a `pkg::path`
string:

```rust
let mut http = rut_vm::HostPkg::new("http");
rut_vm::pkg_fn!(http, ("net/index.rut", "http_status"), (OpaqueRef,) -> i32,
    |vm, r| Ok(status_of(r)));
rut_vm::pkg_async_fn!(http, ("stream/index.rut", "http_body"), (OpaqueRef,) -> Vec<u8>,
    |r| async move { Ok(drain(r)) }); // one row answering Future<Vec<u8>>
// a root row uses "index.rut": ("index.rut", "map_new")
```

The driver resolves every locator against the mounted package's `Spec`
and `ModuleTree` (`ModuleTree::row_of_module_path`, refusing doubled
spellings) through `HostPlan`; a locator that names a different module
path or leaf than the surface declares leaves the body inert and fails
the declared-row contract (`declared but never bound`). The compiler's
identity for the same row is its structured `HostKey { spec, module,
name }`; the linked program's `Func::Host` carries only a dense
`HostBindingId` plus a display-only label (`http:net:http_status`).

### The `.compile()` law

`Session::compile()` is the single terminal step. In order:

1. **mount the builtin surface** — the embedded `builtin` package;
   every package compile is offered the engine's compiled exports;
2. **fold every offered package** — each `.package(..)` fold rides in
   with both halves: its zip goes through `Bundle::parse` (bytes that
   do not parse are the loud `Err(RunError)`), every member mounts
   name-keyed first-wins (the SAME expression as the bundle mount),
   and the package's bodies queue beside the `.host(..)` offers (bound
   to that package's zip-root `Spec` at the install).
   Precedence follows the builder's call order: bundles mount when
   `.bundle(..)` runs, packages when `.compile()` runs — the
   program's own closure outranks the host's linked packages, so a
   locked dep is never silently replaced. A package never claims the
   entrypoint;
3. **close the world** — every offered pkg mounts into the run's
   internal table; the program value already carried its packages, and
   every module compiles into the one program — nothing appends after
   the mount. The reserved
   name is verified here: a pkg named `builtin` adopts the engine
   marker when its bytes are the embedded tree's, and any other tree
   of that name is refused — `Err(RunError)`:
   `` `builtin` is the engine's reserved name — the offered tree is
   not the engine's own bytes; offer it under another name ``;
4. **the host registry** — the driver builds the post-compile `HostPlan`
   over the compilation's `LoadedPackages` (the same `HostBindings`
   `HostKey → HostBindingId` map), installs the engine's flat `builtin`
   rows under their planned binding ids (`HostPlan::install_engine`),
   and installs every offered `HostPkg`: each `.package(..)`'s bodies
   bind to that package's zip-root `Spec`, each `.host(..)` pkg resolves
   by unique package name, and each `.host_for(HostOffer { spec, pkg })`
   binds an explicit key. `HostPlan::bind_pkg_in`/`bind_pkg` resolves the
   structured locators against the mounted `Spec`/`ModuleTree`; a
   declared row the installer does not bind is the loud panic (the
   rut-decl ↔ host-implement contract), while unmounted/unmatched
   locator rows ride a separate inert table never consulted by boot or
   `verify_against`;
5. **compose → compile** — the compile's program check: every `use`
   name in every offered source resolves against the offered world AND
   its consumer's own manifest (nameability is declaration-scoped:
   `deps` ∪ root `dev-deps` ∪ `builtin`; a mounted-but-undeclared head
   is the dedicated D5 diagnostic, its host clause naming the builder
   doors for a hand offer), beside the graph gate (parse panels, file
   cycles, doubled spellings) and parse → check → LIR → link → finish.
   A use-head miss is a `GraphOutput` `Diag` carrying its file and span
   — rendered by `Compiled::render_diags()`, never a `RunError`.

Shape/compose failures (a bad package/source zip, a missing
entrypoint, the `builtin` reserved-name refusal) are `Err(RunError)`.
Compile diagnostics — including unresolved and undeclared use heads —
are NOT errors: they ride inside `Compiled::graph` exactly as they
always did — check `compiled.graph.diags` before trusting
`compiled.graph.program`.

The registry is consumed by `.build()`: every `Func::Host` row's
`HostBindingId` the program declares is resolved against it once, at
boot. A declared-but-unbound function is a **construction error**, never
a mid-run trap. `Compiled::host_plan()` exposes the plan and
`Compiled::host_bindings()` the compiler's `HostKey → HostBindingId`
mapping; `Compiled::host_binding_id(package, module_path, leaf)` answers
one source locator.

## The program value vs the offer

Two doors fill a run: the program value composes (or parses) whole —
`Session::builder().bundle(..)` — and host bodies ride the ONE
non-bundle door, `.host(..)` / `.host_for(..)` (functions are not
program data; `.package(..)` folds a crate's zip and bodies together).

**The walk** ([`rut-native`](#getting-the-crates)) reads a module
directory and answers the program value directly:

| lane | what it does |
|---|---|
| `rut_native::dir_pkgs(dir)` | the closure: `[deps]` recursion (cycle guard, first-mount-wins, name-mismatch is an error), the lock pins vouched at the depot door, url rows served by the depot — a miss is the loud install-first refusal. Answers a `rut_driver::Bundle` (the frozen program; `.pkgs()` the members, `.root_spec()` the root package's mount key — `None` for an unrooted compose). |

The repo's packages with host rows skip the walk entirely — their
crates answer both halves: `ZIP` is the packer's own bytes over
`pkgs/<name>/rut`, `pkg()` binds the bodies. A pure-rut package is
walked like any source — its manifest row names it.

**The program value** — [`rut_driver::Bundle`] — has two origins:
the PACKED ZIP and HANDS:

| door | what it is |
|---|---|
| `Bundle::parse(&bytes)` | a packed **source zip** staged as source pkgs — the one load door: unpacks, validates, identity-checks every embedded dep, nothing compiled; the handle CLONES — parse once, offer many, every offer re-mounts per world |
| `Bundle::builder()` — `BundleBuilder::module(name, src)` / `.root(name or key)` / `.manifest(m)` / `.pkg(pkg)` / `.build()` | composed pkgs — assembly only, never compiles; the run compiles the member when it is offered |
| `.pkg(Pkg::builder(name, src).children(rows).manifest(m).build())` | one package — the open record: source body (host rows included), mounted mod tree, declaration |

`Pkg` is a frozen capsule: reads only — `spec()` (the mount key: the
package's name and the fingerprint of its files), `name()` (the bare
package name), `src()`, `children()` (the mounted mod tree),
`manifest()` (the declaration rows the nameability law reads);
`with_manifest(m)` restamps the declaration (the manifest is content,
so the key recomputes). The builder doors parse their names at the
door and panic on a malformed name. A package that declares host rows
composes through the same `Pkg::builder` door — the rows are source
rows; the composed program rides the run through
`Session::builder().bundle(program)` (first mount wins per pkg name;
the LAST rooted bundle claims the entrypoint).

`builtin` is never offered by the embedder — every compile mounts the
embedded tree, and the typed async surface (`Future<T>`,
`launch_future`, `sleep`, `select2`, `completer`, …) rides its root
exports like the rest of the engine's names; a pkg staged under that
reserved name is admitted only when its bytes are the engine's own, and
refused otherwise (the `.compile()` law above). The packages are
ordinary packages: the host folds their crates' doors
(`rut_ink::pkg(..)`, `rut_http::pkg()`, …) into the chain when the
program's surface needs them
([builtin and the packages](packages.md)).

### Hand mounts carry a manifest

A hand-offered world is lawed by the same declaration table as a walked
one — nameability is declaration-scoped, so a consumer may `use`
exactly the heads ITS manifest names — the manifest just travels
structurally instead of as a file. Two builder doors:

- **Real manifests** — parse the embedded jsonc and stamp it:
  `Pkg::builder(name, src).manifest(parse_manifest(include_str!(
      "../pkg/rut.jsonc"))).build()`.
  A package's own `rut.jsonc` stays the single source of truth (the
  crates' `ZIP` carries it); the hand mount stamps it for an
  embedder-owned package.
- **Ad-hoc surfaces** — `Manifest::lib(name, &[heads])` stamps the
  structural form directly, no json text anywhere. 05's `web` package
  is the worked example: embedder-registered, no artifact, no path/url
  — a structural-only declaration of the heads its sources name.

A hand offer has no walk edge, so D5's mount edge renders the
structural clause — *"offered by the host"* — and the fix names the two
builder doors, never a file
([dependency kinds](dependency-kinds.md)). Declared-unused rows stay
legal: the law bounds uses by declarations, never declarations by uses.

The wasm playground rides the same law with a host-side default: the
page's compile lane accepts an optional consumer manifest (jsonc)
beside the source — `compile_manifest` on the wasm engine (a manifest
that does not parse returns as a span-0 diagnostic) — while plain
`compile` defaults the program's declaration to the offered lib
names (`ink`, `flow`, `json`, `http` —
`builtin` is auto-mounted and its intrinsic rows are engine-bound, so
offering it is free by law), computed from the
world the host actually mounts. A `use` outside the declared set is D5.

## Url deps — the depot (`Depot` + `HttpRemote`)

The embedder supplies exactly three things: the fs policy
([`Disk`](#the-two-seams-rut-native)), the dep depot
([`Depot`]), and its own runtime for the wire. Url-free projects and
packed source zips are closed — they load with no depot primed at all.

The store is the DEPOT: `rut_driver::FileDepot::at(&mut fs, &rut_home())`
— the global dep store the CLI lanes ride, shared across projects, warm
without per-project state. A primed row vouches its pin: `put(name,
url, artifact, tree)` derives the sha256 inside and rides the meta
back (the lock render's input); `entry(name, sha, url)` reads the
metadata + the body — the vouching read, the pin gate at the mount
door. A row whose sha does not match the lock's is a miss (the loud
`rut install` recipe), never a fallback.

The WIRE is `rut_native::HttpRemote` — install's own machinery,
invisible to the driver: `get_bytes` GETs (redirects on, loud status
errors, a size cap, hard timeouts — 10 s to connect, 60 s for the
whole request) and caches nothing; the store's publish is install's
verify-then-rename, never a side effect of a fetch. `HttpRemote::online()`
is the wire-armed constructor.

**Guaranteed-offline loads** (tests, CI, wasm-adjacent hosts, and — by
default — every load): prime a closed-world depot, then pack over it.
Vendored bytes play the wire — the primed `put` is the
stand-in for the GET:

```rust
let mut depot = rut_native::MemDepot::new();
for (spec, url, bytes, tree) in vendored_rows {      // parsed from rut.jsonc
    use rut_driver::Depot as _;
    depot.put(spec, &url, &bytes, &tree)?;           // prime the depot (sha derives inside)
}
let packed = rut_driver::Packer::builder(&fs, &depot)
    .build()
    .pack(project_dir)?;
let program = rut_driver::Bundle::parse(packed.bytes())?;
```

**Memory hosts** (wasm, in-process tests) prime the same closed world
— `MemDepot` IS the in-memory depot; the bytes arrive however the host
gets them (a browser `fetch` bridge, vendored maps, test fixtures).

The walk still owns WHAT the bytes are: the pin is **lock law** — the
root's `rut.lock` (url → sha256), verified at the depot door on every
load — fresh fetch, store hit, primed fixture.

## Packed source zips

A source zip is the same contract zipped — loading it never fetches
(packed artifacts are closed; their closure rode inside at pack time):

```rust
// from bytes (embedders, tests, wasm): unpack + validate ONCE —
// the handle CLONES across runs (Session::builder().bundle(program.clone()))
let program = rut_driver::Bundle::parse(&bytes)?;
```

The zip stages as source pkgs — every package (root and embedded deps)
is source, first-mount-wins, and the root's package name claims the
default entrypoint. Wasm hosts `include_bytes!` a package crate's
`ZIP`, or the zip their own build script embedded through
`embed_zip`, and parse through `Bundle::parse`. The layout, the placement grammar,
and the identity law are [source packages and the source zip](source-zip.md).

**What to take from a url.** A url dep's bytes are a source zip: the
store's extracted tree mounts as an ordinary directory package, so the
consumer's own toolchain compiles it in the same whole-closure run. That
is the engine's instantiation law read from the embedding side — a
request the owner never saw in its own build still compiles: the owner's
generic body is a template in its compiled data, and the consumer's
specialization is lowered from that template into the program once per
instantiation, with the Linker keeping one body per key program-wide
([the compilation model](compilation-model.md)). There are no separately
published exports to bind: the whole closure compiles from source in one
run.

## The two seams (`rut-native`)

| API | Meaning |
|---|---|
| `Disk` (implements `rut_driver::Fs`) | the real filesystem — the walk's read/list/write half over std, STRING keys (`/`-joined), the UNFOLLOWED entry type on `list` (a symlink to a dir is not a dir — the walk never descends links) |
| `MemDepot` | the closed-world depot — a primed `BTreeMap` keyed `(name, sha, url)`; data only, no law inside (the closed-world flavor of install's validate-before-publish and the embedder tests) |
| `HttpRemote` | the wire: `get_bytes` (install's fetcher — a miss GETs under hard timeouts and caches nothing; the store's publish is install's verify-then-rename) and `online()`. The conventional embedder depot is `FileDepot::at(&mut fs, &rut_home())` — the home explicit, the wire invisible to the driver |
| `dir_pkgs(dir)` | one package directory — and, recursively, its `[deps]` — as the program value (`rut_driver::Bundle`): the packer stages the whole source closure without compiling, and `Bundle::parse` answers it. Url rows resolve through the handed-in depot — a miss is the loud install-first refusal |
| `pack_dir(dir)` | one package directory's SOURCE ZIP bytes — the one packer over the real filesystem and an empty `MemDepot` (`path` rows resolve from disk; a `url` row is the loud install-first refusal — this lane never fetches). The bytes every embedded package zip is made of — a package crate's `ZIP` is `embed_zip("../rut", "pkg")`'s output |
| `embed_zip(dir, name)` | a BUILD script's door — `pack_dir(dir)` written to `$OUT_DIR/<name>.zip` with `rerun-if-changed` armed on `dir`; the lib reads it with `include_bytes!(concat!(env!("OUT_DIR"), "/<name>.zip"))`. The lane a package crate's own `build.rs` rides, and the lane a host embeds a pure-rut package it offers without a filesystem (`rut-wasm`'s `flow` + `json`) |
| `rut_home()` | `$RUT_HOME` → `$HOME/.rut` → the degenerate `.rut`, read per call — the env law's one home |

## The run chain API (`rut-driver`)

| API | Meaning |
|---|---|
| `Session::builder()` | the compose lane: `.bundle(program)` (the program is CONSUMED — its packages move into the run, each file parsed once at its mount; first mount wins per pkg name; the last rooted bundle claims the entrypoint), `.package(pkg)` (the package fold — one door over both halves: the zip mounts as a library, never claiming the entrypoint, and the bodies bind to the zip-root `Spec` beside the `.host(..)` offers), `.host(host_pkg)` (the binding lane — unique package name; ambiguous → panic), `.host_for(HostOffer { spec, pkg })` (explicit package key), `.build()`, `.compile()` ([the law](#the-compile-law)) |
| `Package { zip, hosts }` | a package as its crate hands it over — BOTH halves, an open input record: `zip` (the source bytes `rut pack pkgs/<name>/rut` answers), `hosts` (the bodies of the package's own rows as locator-keyed `HostPkg`s; empty for source alone). Constructors: `Package::source(zip)`, `Package::with_hosts(zip, hosts)`, `pkg.bundle()` (the source half through the one load door). Every package crate's `pkg()` answers one ([Packages](packages.md)) |
| `Compiled { graph, hosts }` | the compiled graph (diags inside — check `graph.diags` before trusting `graph.program`), the host registry every offer installed, `Compiled::render_diags()` (the diagnostics rendered against the run's own mounted files — nothing for the caller to supply), `Compiled::ir_dump()` — the record's own IR read, `Compiled::host_plan()`, `Compiled::host_bindings()`, and `Compiled::host_binding_id(package, module_path, leaf)`. A `Compiled` is composed, never assembled: `Session::compile()` is its only source |
| `Bundle::parse(&bytes)` | unpack + validate a packed source zip ONCE (placement grammar, dep identity) — the handle CLONES (parse once, offer many) |
| `Bundle::builder()` / `BundleBuilder::module / root / manifest / pkg / build` | the compose lane over HANDS: `module(name, src)` starts a source root, `.root(name or key)` designates an added package as the root by name or mount-key spelling; `.pkg(Pkg)` adds a package; `.build()` freezes (the root's manifest rides the bundle). The builder doors parse their names at the door and panic on a malformed name |
| `Pkg::builder(name, src)` / `.children(rows)` / `.manifest(m)` / `.build()` | the open record — a source body (host rows included), its mounted mod tree, its declaration; the name parses at the door (a malformed one panics) |
| `Pkg` reads | `spec()` (the mount key) · `name()` (the bare package name) · `src()` · `children()` · `manifest()`; `with_manifest(m)` restamps the declaration |
| `program.host_plan()` | the pre-compile `HostPlan` — `HostKey → HostBindingId`, `HostDemand` rows (`demand()`), declared `HostPkgContext` (`context()`), the flat `expected()` table, and locator lookups (`binding_id`/`binding_id_in`/`binding_id_for_key`); `program.host_binding_id(package, module_path, leaf)` resolves one exact source locator (`program.expected_host_fns()`/`host_pkg_ctx()` remain shortcuts to `expected()`/`context()`) |
| `HostDemand` / `HostOffer` | `HostDemand` is the pre-compile snapshot of every declared `Linkage::Host` row (`HostDemandRow { spec, package, module_path, leaf, key, id, params, ret }`); `HostOffer { spec, pkg }` officially binds a `HostPkg` to one exact package key via `.host_for(offer)` |
| `RunError` | why a run refused to compose — shape/compose failures only (a bad archive or name, a missing entrypoint, the `builtin` reserved-name law); the message IS the diagnostic. Compile diagnostics ride `Compiled::graph.diags` |
| `bundle::{parse_manifest, read_srczip, write_srczip, rewrite_for_zip, fp16_of_tree, ..}` | the source-zip codec, the `rut.jsonc` grammar, the identity law, the entry helpers — pure, in-memory |
| `pack::{Packed, Packer, PackerBuilder, PackError}` | the directory's one door: `Packer::builder(&fs, &depot)` takes the two seams, `pack(dir)` walks the closure and answers `Packed` (the source-zip bytes) |
| `EntryMeta::of(name, url, artifact)` / `EntryMeta::sha256_of(bytes)` | the depot entry's record — the ONE hashing door (the pin arithmetic lives behind it) / the bare-hex read for a pin that names no entry yet |

The driver is provably pure: no fs, no net, no walk, no `std::path`
anywhere in `rut-driver` — everything with a filesystem or a wire
lives in `rut-native`.

## VM API (`rut_vm::interp`)

| API | Meaning |
|---|---|
| `Vm::builder()` | the construction door: `.program(rc)` for embedders holding a compiled `Program` value, or `Vm::new_from_compiled(x)` (anything `IntoVmParts` — the driver's `Compiled`) seeding a builder, each plus `.limits(l)` / `.hosts(registry)`, ending at `.build() -> Result<Vm, VmError>`. Unset limits ⇒ `Limits::default()` — uncapped, the mechanism law; explicit setters win over the seeded parts |
| `HostRegistry::new()` | an empty binding table (the raw lane) — keyed by dense `HostBindingId` |
| `HostPkg::new(package)` | a pkg builder; rows register at structured locators `(module_path, leaf)` — exact module paths under `src/` (`"index.rut"`, `"net/index.rut"`) — through `register`/`register_async`, or directly by `HostBindingId` through `register_at`/`register_async_at`; one row per locator/binding |
| `pkg_fn!` / `pkg_async_fn!` | the builder's sugar: one locator → one row / the async twin registers one row answering `Future<T>`; the element is the structured pair `("net/index.rut", "connect")` |
| `pkg_fn_at!` / `pkg_async_fn_at!` | the explicit-`HostBindingId` twins of the builder macros |
| `hosts.register::<_, (P…), R, _>(id, f)` / `hosts.register_async::<_, (P…), R, _>(id, f)` | the raw lane: bind one body under its dense `HostBindingId` (from `HostPlan::binding_id`) |
| `plan.bind_pkg(pkg)` / `plan.bind_pkg_in(spec, pkg)` / `hosts.install_host_pkg(&ctx, bound)` | resolve a `HostPkg`'s locators against the mounted packages through the plan's `Spec`/`ModuleTree` index and install the `BoundHostPkg` against the declared `HostPkgContext` |
| `plan.install_engine(&mut hosts)` | install the engine's flat `builtin` rows under the planned binding ids (`HostKey::builtin(spec, leaf)` = `(builtin Spec, ModuleId(0), leaf)`) |
| `hosts.verify_against(&expected)` | the raw lane's net: panic on declared-unbound / bound-undeclared / signature drift (engine binding ids skipped) |
| `vm.program()` | the compiled program (read-only) |
| `vm.call::<A, R>(export, args)` | call an export with Rust values, get a Rust value back ([value boundary](value-boundary.md)) |
| `vm.resume::<R>()` | resume a budget-parked call after refueling |
| `vm.run_until_idle(wait) -> Result<Idle, Trap>` | the driving protocol — the one loop a host needs ([the contract](#the-embedders-driving-contract)) |
| `Wait::Block` / `Wait::NonBlock` | the parking policy: `Block` parks on host completions (the native lane); `NonBlock` never parks — it answers `Idle::WouldBlock` (the wasm lane) |
| `vm.run_ready()` | drain the async task queue once; returns tasks run |
| `vm.next_deadline() -> Option<u64>` | the earliest timer deadline, if any |
| `vm.set_now(t_ms)` | advance the virtual clock |
| `vm.pending_tasks() -> usize` | unfinished async work |
| `vm.fuel_used()` / `vm.add_fuel(n)` | fuel telemetry / refuel door |
| `vm.heap_usage()` / `vm.heap_peak()` | heap telemetry — live bytes / high-water mark |
| `vm.alloc_opaque_str(s)` | mint an `opaque` box over host-built text (the logger's named logger) |

### The embedder's driving contract

Build, call the offer function, drive to idle, handle the trap — the engine
owns the loop; the host names only its parking policy:

```rust
match vm.run_until_idle(rut_vm::interp::Wait::Block) {
    Ok(rut_vm::interp::Idle::Drained) => {}, // every task retired
    Ok(rut_vm::interp::Idle::WouldBlock) => unreachable!(), // NonBlock only
    Err(trap) => { /* print and exit; other frames may stay pending */ }
}
```

- **`Wait::Block`** — the native embedder's policy. When nothing but
  settling host futures remains, the driving thread parks on the
  machine's wake cell — every completer's `complete`/`fail` bumps it —
  and wakes only to work worth doing. A host worker that never
  completes hangs the run **by law**: no wall-clock budget, no hang
  guard — best-effort cancellation is the disclosed contract.
- **`Wait::NonBlock`** — never parks (the wasm lane: a JS host can
  only settle outside this call, so a parked thread could never wake).
  The door answers `Idle::WouldBlock` the moment only host-parked work
  remains, and the embedder yields and re-enters.
- The first trap propagates as `Err(Trap)` — other tasks may stay
  pending; the embedder exits.

The raw doors under the protocol stay public for tooling and tests
that drive by hand — `vm.run_ready()`, `vm.next_deadline()`,
`vm.set_now(t_ms)`, `vm.pending_tasks()` — and the virtual clock keeps
its law: drive with finite fuel and `vm.set_now` for deterministic
tests ([resource limits](resource-limits.md)).

## Limits

```rust
pub struct Limits {
    pub fuel: Option<u64>,          // ops per turn; None = unlimited
    pub heap_limit_bytes: Option<u64>,
}
```

Exhaustion surfaces as a resumable trap ([resource limits](resource-limits.md)):
fuel is ticked per op, the heap budget is charged at every allocation,
and there is no separate interrupt lane. A trap inside re-entrant work
propagates to the embedder parked at the host op; `vm.resume::<R>()`
re-runs the turn.

## Native function rules

- A body is `FnMut(&mut Vm, P…) -> R` or `-> Result<R, Trap>`; the Rust
  parameter types **are** the declared row (compile error at the register
  site for a type that does not cross — [value boundary](value-boundary.md)).
- Native functions run **outside** the op budget. The host is trusted to be fast —
  or to hand the work to a future ([async host functions](host-fns.md)).
- Re-entrancy: a body may call `vm.call` on rut offer functions. Nested calls draw
  the same fuel pool; borrows held by the outer body are guarded
  ([value boundary](value-boundary.md)).
- Failures are values: return `Err(Trap)` — `Trap { kind, msg }`. The function
  traps cleanly and the error propagates as an `Err` to the embedder with
  the rut backtrace intact. Traps never unwind Rust.

| `TrapKind` | raised by |
|---|---|
| `OutOfFuel` | budget exhaustion |
| `OutOfMemory` | heap limit |
| `Interrupted` | reserved — no producer in this build (the interrupt lane does not exist) |
| `Overflow` / `DivByZero` | arithmetic |
| `IndexOutOfBounds` | sequence access |
| `Panic` | `panic` |
| `BadUnbox` | a failed unbox |
| `NilDeref` | nil where a reference is required |
| `Invalid` | everything else, including boundary mismatches |

## The engine's own natives

The VM boots with compiler-lowered internal native calls in the same
dispatch family — the `str`/`bytes` members, the `f"..."` concatenation
lowering, array length/slice, and the launcher/collection natives. They
are `Op::CallNat` call slots fixed at boot, never IR-level special
forms; they mint no host row and hosts never register them.

The engine's host-backed intrinsic rows (`reflect_*` free rows and the
`StackTrace`/`Weak` members) are ordinary `Func::Host` rows and are not
registered by the embedder either: the run chain installs them through
`HostPlan::install_engine`
(equivalently `HostRegistry::install_engine`) under the binding ids the
plan assigned to the compiler's flat `builtin` host keys —
`HostKey::builtin(spec, leaf)` = `(builtin Spec, ModuleId(0), leaf)`,
covering the `reflect_*` rows and the `StackTrace`/`Weak` members
(`capture_stacktrace`, `trace_len`, `weak_new`, …). Those ids are marked
as engine bindings and skipped structurally by `verify_against`. The
`builtin` name is the engine's: the compose door admits a pkg of that
name only as the engine's own bytes (see [the `.compile()` law](#the-compile-law)),
and a user package merely named `builtin` keeps its ordinary module rows
(marked only by `Pkg.engine_builtin`). Compiler-lowered inline/launcher
intrinsic rows mint no host row at all.

## Packages (`rut-<name>`)

A package that declares host rows is a crate — `pkgs/<name>/host` =
`rut-<name>` — and the crate is the package's only door to a Rust
host: `ZIP` (the packer's bytes over `../rut`) + `pkg()`, which
answers a `rut_driver::Package` — BOTH halves at once. Fold it through
the chain — `.package(rut_ink::pkg(|s| println!("{s}")))` — and it
mounts at `.compile()` and installs against the rows snapshot (see
[host functions](host-fns.md) for the
asymmetric contract — locator rows the driver cannot resolve (an
unmounted package or an undeclared locator) ride a separate inert table,
never consulted by boot or `verify_against`, so hosts blanket-install
their subset). The halves stay separately reachable:
`pkg.hosts` rides `.host(..)` (unique package name) or
`.host_for(HostOffer::new(spec, hp))` (explicit key) when a host must
not mount sources, and `ZIP` parses through `Bundle::parse` when a host
compiles without a chain. The engine surface `builtin` is not a `pkgs/`
row and has no
crate: its source lives at `crates/rut-driver/builtin/`, embedded by
the driver, and its engine host rows are installed through
`HostPlan::install_engine`.

A pure-rut package (`flow`, `json`, `sse`) declares no row, so it has
no crate and no `pkg()`: it is source — name it in the manifest and
walk it, or, on a host with no filesystem, embed its directory at
build time:

```rust
// build.rs — the host embeds the pure-rut packages it offers
fn main() {
    rut_native::embed_zip(std::path::Path::new("../../pkgs/json/rut"), "json");
}

// src/lib.rs
const JSON_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/json.zip"));
let program = rut_driver::Bundle::parse(JSON_ZIP)?;   // the same one load door
```

| crate door | binds |
|---|---|
| `rut_ink::pkg(sink)` | `ink`'s two host rows, routed to a `FnMut(&str)` sink |
| `rut_http::pkg()` | the HTTP lanes over reqwest (native builds; the `reqwest` cargo feature, default-off); `rut_http::pkg_with(f)` is the fixture twin, returning `(rut_driver::Package, HttpFixture)`; `rut_http::pkg_over(Arc<dyn HttpBackend>)` binds the same seven rows over YOUR transport, and on wasm32 `rut_http::pkg_fetch()` binds them over the browser's `fetch` ([below](#the-http-packages-transports)). The rows live in `http`'s own module tree and register at exact module-path locators — `("net/index.rut", "http_send")` + the readbacks, `("stream/index.rut", "http_body")` / `("stream/index.rut", "http_stream_next")` |

## The `http` package's transports

The `http` package binds no transport of its own. The seven `http` rows
are the surface; the transport is a door the embedder picks:

| door | transport | gate |
|---|---|---|
| `rut_http::pkg()` | reqwest (one shared blocking client, one worker thread per request) | the `reqwest` cargo feature; native targets only |
| `rut_http::pkg_with(f)` | an injectable fixture keyed on method+URL, walking its chunk schedule on the virtual clock | feature-free; returns the `HttpFixture` settle handle |
| `rut_http::pkg_over(backend)` | YOUR backend — any `Arc<dyn HttpBackend>` | feature-free |
| `rut_http::pkg_fetch()` | the browser window's `fetch` | the `fetch` cargo feature, wasm32 only |

All four bind the same rows over the same seam — only `send` differs.

### The `HttpBackend` contract

One trait, one method — the whole transport:

```rust
pub trait HttpBackend: Send + Sync + 'static {
    fn send(
        &self,
        req: &HttpRequest,
    ) -> Pin<Box<dyn Future<Output = Hosted<HttpResponse>> + 'static>>;
}
```

`HttpRequest { method, url, headers, body }` carries the crossing
parts verbatim: the canonical verb, the `"\n"`-joined `Name: value`
header block (empty = none), and the raw body bytes (empty = none —
the disclosed empty-vs-none merge).

The contract, in order:

1. **Answer the returned future ONCE, at HEADERS.** Success resolves
   with `Hosted::new(resp)` where `HttpResponse::streaming(status)`
   returns the response half and an `HttpBodyWriter` you keep.
   Transport trouble resolves with `Hosted::new(HttpResponse::failed(msg))`
   — status 0 plus the message; its body is born dead, so the read lanes
   degrade to empty / immediate EOF.
2. **Then drive the writer — from any thread**: `push_chunk(bytes)`
   feeds one chunk (a parked stream read wakes and takes the queue's
   front, FIFO), `end()` is the clean EOF, `fail(msg)` the sticky
   mid-read death (the queued chunks stay readable — they did arrive).
   The terminal flags are sticky.
3. **Never block the VM thread.** Do the wire work on your own
   threads/tasks; the future's `oneshot` and the writer (atomics + a
   Mutex slot, waiters woken outside it) are the only shared state.
   This is also why `push_chunk` is safe to park on: it is YOUR
   worker thread that stalls, never the VM.

Backpressure is inherited, not implemented: `push_chunk` is the
budget gate's home — once `HttpBodyWriter::DEFAULT_STREAM_BUDGET_BYTES`
(64 × 16 KiB ≈ 1 MiB) sits queued and unread, the next push PARKS the
calling thread until readers drain below the bound (the one-shot body
drain stands the gate down — its answer IS the whole body). A slow
guest backs the pressure out to your socket; you get TCP flow control
for free. Cancel is a drop: a cancelled read's handler future drops its
guard, which marks the source, so `writer.cancelled()` goes true, and a
backend that checks it between chunks drops its response there — the
connection closes with the cancelled frame. A backend that never
checks keeps the disclosed best-effort lane (the mark is sticky; no
reader ever sees more than `nil` + `read_error() == "cancelled"`).

The minimal backend — a thread per request, the reqwest lane's own
shape:

```rust
struct ThreadBackend;

impl rut_http::HttpBackend for ThreadBackend {
    fn send(
        &self,
        req: &rut_http::HttpRequest,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = rut_vm::Hosted<rut_http::HttpResponse>> + 'static>,
    > {
        let req = req.clone();
        let (tx, rx) = rut_vm::oneshot::<rut_vm::Hosted<rut_http::HttpResponse>>();
        std::thread::spawn(move || match transport::send(req) {
            Ok((status, body)) => {
                let (resp, w) = rut_http::HttpResponse::streaming(status);
                let _ = tx.send(rut_vm::Hosted::new(resp)); // HEADERS — send resolves here
                for c in body.chunks(16 * 1024) {
                    if w.cancelled() { return; }    // the wire-abort: drop the wire
                    w.push_chunk(c.to_vec());       // bounded — may park this thread
                }
                w.end();                            // clean EOF
            }
            Err(msg) => {
                let _ = tx.send(rut_vm::Hosted::new(rut_http::HttpResponse::failed(msg))); // status 0
            }
        });
        Box::pin(async move {
            rx.await.unwrap_or_else(|_| {
                rut_vm::Hosted::new(rut_http::HttpResponse::failed("send cancelled".to_string()))
            })
        })
    }
}

// the seven rows bind over it like any pkg's host rows — fold the
// package through the chain (zip + bodies, bound to the package's Spec):
let compiled = rut_driver::Session::builder()
    .bundle(program)
    .package(rut_http::pkg_over(std::sync::Arc::new(ThreadBackend)))
    .build()
    .compile()?;
```

### The wasm lane — `pkg_fetch`

On wasm32 the `fetch` cargo feature (target-gated
`wasm-bindgen`/`web-sys`/`js-sys`, default-off like the reqwest lane)
exposes `rut_http::pkg_fetch()` — the same seven rows over
the browser's `fetch`, the playground's transport:

- `send` resolves at HEADERS: the engine polls the returned future,
  which awaits the `fetch` and mints `streaming(status)`, then spawns
  the body pump through the `ReadableStream` default reader — ONE read
  per step, so the JS microtask queue drains between steps and the VM
  thread never blocks.
- The budget gate's wasm flavor is park/resume: a JS thread has no
  condvar (a park there would block the whole world), so the pump
  checks `parked_at_budget()` between reads and re-arms itself one
  macrotask at a time; the guest's one-pop-per-await pacing drains
  below the bound and the next tick resumes the pump. The stream's
  internal buffer fills, the browser slows the socket — real
  backpressure all the same.
- Cancel is the same between-chunk wire-abort (the `cancelled()`
  probe drops the reader, the connection closes).

The RUN shape follows the thread: chunks land from JS microtasks, so
they can never settle inside the synchronous `run` export. When a
session's main has retired, no timer is armed, and only host
completers remain pending, the wasm engine PARKS — the run envelope
carries `"parked": true` beside a null trap — and `resume` re-drives
the parked machine one macrotask leg at a time; a page pumps until
idle. A window-less host (node, the smoke lane) answers the immediate
status-0 transport failure — no JS call, no panic — so an offline run
completes synchronously inside the first run envelope, body and
stream lanes degrading exactly as `HttpResponse::failed` discloses.

## In-tree examples

- [03 — Plugin](../examples/03-plugin.md): a Rust chat server driving a rut
  moderator plugin, loaded from a module directory and from a packed
  source zip; re-entrant `emit` crossings.
- [06 — GitHub viewer CLI](../examples/06-github-viewer-cli.md): mounts
  the repo's packages through the manifest walk and the crates' doors,
  binds example-local I/O rows, launches an async offer function,
  and pumps the driving loop to idle.
