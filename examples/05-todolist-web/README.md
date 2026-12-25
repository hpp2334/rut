# 05-todolist-web — a web page whose brain is rut

One page app — a todolist with a simulated server — where **every DOM
move and every timer goes through ten declared host crossings**, and
the page's brain is a **rut project of TWO packages** (`rut/`): `ui`
(the framework — the atom store machinery, the t1 widget framework,
the component vocabulary) and `biz` (the domain-as-
mutations and the app shell), with the `web` crossing in
its own pkg dir (`web/`, `rut.jsonc` + `src/index.rut` — the rows are
`export host function` decls; it rides no
deps row; the embedder registers it). Three `rut.jsonc` total, two of
them consumer packages.
Pure rut: no `main` loop on the rut side, no event loop, no async
keywords. The host (web-sys on wasm32, a fake-DOM twin on native) owns
the loop; rut owns the state.

The page's UI is not hand-built DOM: the app composes **widgets**, and
the framework's keyed diff lowers them to those same ten crossings.
Biz speaks widgets, handles and mutations; tags, struct tokens,
listener ids and the patch loop are the framework's private business —
literally: the store's machinery is file-private inside `ui`, and biz
cannot name it even to import it.

The `web` crossing is **example-local** by the phase-0 survey's
decision: the crossing is **example-local**, declared in its own
pkg dir (`web/` — the shape law's fold; it still rides NO deps
row, so the two-package count is unchanged). Both lanes register it
by hand (`src/mount.rs`), the std `ink` precedent.

## What it teaches

**1. The async pattern: a hand-written machine.** rut has
async/await today ([async](../../docs/src/reference/async.md), the
[async tutorial](../../docs/src/tutorial/async.md) — 06's brain runs
on it), but this app keeps its asynchronous shape HAND-WRITTEN: a web
page's async facts are DOM events and timers, and they cross as
host-enqueued turns through doors named for their events. The pattern:

* **state lives in ONE container the host holds.** rut has no mutable
  module state (module consts are load-time literals —
  [modules and visibility](../../docs/src/reference/modules-and-visibility.md)), so
  `main` builds `AppRoot{world, t1, toggles, removes}` and RETURNS it
  as an opaque; the pump hands it back on every turn:

  ```rut
  offer function main() -> opaque;
  offer function on_click(c: opaque, id: str, detail: str) -> (?opaque, str);
  offer function on_input(c: opaque, id: str, value: str) -> (?opaque, str);
  offer function on_timer(c: opaque, tag: str) -> (?opaque, str);
  ```

* **THE ABI IS THE PAGE: `main` + the doors — nothing else.** The
  DOM-free store probes are their own module dir
  (`tests/store_probe/`, `import { World, world_boot, Todo } from "app"`);
  the law gate counts the module's exports and fails on a fourth.
* **every asynchronous fact enters through a DOOR NAMED FOR ITS
  EVENT.** One door per struct — `on_click`/`on_input` for DOM events
  (the glue owns the listener rows and derives the `offer function` from the
  row's event name), `on_timer` for the clock; the host is the only
  writer of the queue (a FIFO with a re-entrancy guard — `events are
  queue, never stack`).
* **the turn answers the offer-err pair** (err-channel phase 3). A
  clean turn returns `(opaque(c), "")` — the container re-crosses, the
  state-crossing law made explicit. A SOFT FAILURE returns
  `(nil, why)`: the pump decodes the err, reports it, and **keeps
  draining** — the page lives, the container stays usable. A panic is
  still drift: it kills the pump loud and never crosses as data. The
  twin containment proofs live in `tests/todolist_app.rs`
  (`softfail.rut` isolates the law).
* **the "server" is a request table, not a scheduler.** An add never
  touches the list: the machine's `add_m` mutation books a `Req` row
  (tag, kind, latency) and the UI books one
  `tim_after(req.latency, req.tag)` — the host's clock
  ([async](../../docs/src/reference/async.md)). The
  list changes only when the timer's turn runs the `answer_m` mutation
  — the one commit point, per-kind latency (add 400 / toggle 250 /
  remove 120 ms) so deadline-ordered commits are *visible across
  kinds*. A rejected title and a lost id are ANSWERS (data the turn
  reads — the `(line, err)` pair), not traps; an answer naming no
  booked row traps loud.
* **the round trip is visible in the tree**: the pending line
  `... title` paints immediately (the `t1-text--pending` variant), an
  in-flight row's title wears the same variant, and the committed row
  appears only when the answer lands as its own turn.

This shape holds: rut's async lane has landed since ([async](../../docs/src/reference/async.md))
— real futures, `select2`/`select_all`, `sleep` — and this app keeps
its request-table shape with `tim_after` as the host's clock. The
app's turn law and store semantics do not change.

**2. The widget framework: biz never sinks to the DOM.** The framework
makes a UI a VALUE:

* **widgets are plain rut data** — one fat `Widget` struct with
  payloadless kind/variant enums (the json ruling's shape,
  [enums](../../docs/src/reference/enums.md))
  and recursive `[Widget]` children. `view(r)` is a PURE function
  from app state to a `Widget` tree; it runs no crossing and writes no
  cell.
* **the lowering is framework-private and total.** `view` returns go
  through `t1_render`, whose diff lowers through ONE table mapping
  each kind to its tag, struct tokens and event — `check` lowers to
  `button[role=checkbox]` with the `t1-check--on/--off` token, `col`
  to `div.t1-col`. A control with children, a Text without a variant,
  or a listener without an event mutation is a LOUD lowering panic.
* **the keyed diff patches in place.** Match children by key
  (`.key(...)`, defaulting from `.hook(...)`) with PATH keys, fire
  only deltas: nothing changed = nothing fires, a toggle is exactly
  one struct-token patch, a reorder is re-appends (appendChild moves),
  gone keys retire their listeners. No clear-and-rebuild paint
  exists — which is also what makes the CSS transitions in
  `index.html` possible: nodes survive long enough to animate.
* **event mutations as props, not ids** (tur's onClick law —
  github.com/hpp2334/tur). Widgets CARRY their event mutations
  (`.on_click(m)`, `.on_input(m)`, `.on_row(m, id)`); the framework
  owns the listener-id registry, resolves the firing id to the
  widget's own wiring, and runs it through the ONE write lane. The
  row's arg is BOUND AS DATA (`.on_row(w.toggle_row, t.id)` — no
  runtime closure); a stale or unknown id is a loud miss.
* **reads are reactive props, never pulls** (tur's
  `Text({ text: derive(...) })`). The view wires RECIPES —
  `.value_of(draft_view$)`, `.text_of(status_line$)`, and whole
  reactive subtrees via `live(list_tree$)` (tur's Each) — and reads
  NOTHING; `t1_render` resolves the deriveds at the RENDER DOOR, so
  pull-on-read freshness lands exactly where the tree meets the page.
  Every write is a mutation (`ctx.set` inside); the only imperative
  verb left is `m.run(arg)` at the timer door.
* **styling is a token contract.** `index.html`'s stylesheet keys
  ONLY the lowered tokens (the `t1-*` families, the fixed utility
  ladder, variant tokens); the app spells no struct and the stylesheet
  names no widget field. The lowering table IS the styling contract,
  and
  the twin asserts it.

**3. The two-package store: jotai's shape over generic handle
verbs** (the design records, decision by decision, the reversal of the
declared-DAG / flush design). The store is the `ui` package's kernel,
decoupled from
biz by construction — nothing in it names a todo, a list, or an app
(the [opaque](../../docs/src/reference/opaque.md) motivating pattern:
the reactivity library over opaque
cells). Biz owns HANDLES; the machinery is ui-private. The whole
surface is two verbs and four minting calls:

```rut
// the ui package's kernel — everything else about it is private
store.source<T>(v)                     -> Source<T>      the general cell
store.source_str(v)                    -> Source<str>    the str lane
store.derive<T>(function (ctx) -> T)         -> Derived<T>     deps DISCOVERED
store.mutation<A, R>(function (ctx, a) -> R) -> Mutation<A, R> the write program
a.get()                                -> T              THE read (handle)
a.set(v)                               -> nil            the plain write (Source)
m.run(arg)                             -> R              the invocation (Mutation)
ctx.get<V>(a.as_readable()) / ctx.set<R, A>(w.as_writable(), v)  the ctx forms
store.recompute_count() / store.deps_of<V>(a.as_readable())       observability
```

* **handles are keys that KNOW their store.** `Source<T>` carries its
  id and seed; `Derived<T>` carries its id; `Mutation<A, R>` carries
  its id — plus a PRIVATE store back-ref each, so the two verbs live
  ON the handles and the app never touches a store object after boot.
* **the machinery is the handles' shared members** —
  `Source<T>`/`Derived<T>` carry `atom_id` + `materialize`,
  `Mutation<A, R>` carries `atom_id`, and the store verbs take the
  public `Readable`/`Writable` interface objects. The handle declares
  its conformance on its own head; the members are `public(pkg)` (a
  package-local conformance), and ui mints the box at the public
  `as_readable`/`as_writable` conversion. They are key plumbing, not
  verbs, and the law gate greps them out of biz's vocabulary
  ([functions, closures, generics](../../docs/src/reference/functions-closures-generics.md)).
  Biz cannot name the store verbs at all — and a `Derived<T>`
  carries no `set`, which is how `Derived` being unwritable is
  enforced AT THE TYPE LEVEL, not by a runtime check first. The ctx
  verbs take the interface objects, so their call sites spell the
  conversion: `ctx.get<V>(a.as_readable())` /
  `ctx.set<R, A>(w.as_writable(), v)`.
* **freshness is PULL-ON-READ.** `get` recomputes a stale derived at
  most once per write-set: the rail is a generation map, a write bumps
  the written atom, a derived's recompute bumps its own gen (what
  downstream staleness keys on), and a get serves the cache until a
  recorded dep gen moves past the reader's `seen`. There is NO flush,
  no dirty set, no refresh — the survey's turn-boundary refresh is
  retired; `paint` has no flush line, and the view's first get
  computes what this turn's writes staled.
* **deps are DISCOVERED, never declared.** A derive is a first-struct
  function — `store.derive(function (ctx) -> str { ... })` — and the `ctx.get`
  calls inside it ARE the dependency declaration, recorded as a side
  effect of answering each read, re-discovered fresh on every
  recompute. A stale declaration is impossible by construction;
  `store.deps_of(a)` reads the graph the store actually walked. The
  domain has exactly one derived: `counts$`, `"N open | M done |
  K in flight"` — the counts line law is proven THROUGH the
  derivation. Discovered edges admit cycles, so the cycle guard (an
  in-flight set) is back: a self-reading derive panics loud.
* **the ctx asymmetry is the purity law.** A derive's ctx exposes
  `get` ONLY — a derive is pure by construction. A mutation's ctx
  exposes `get` + `set` — every multi-step write is a mutation function,
  and all writes land in the ONE write lane inside the store.
* **the str lane equality-skips; the general lane never does.** An
  equal-content write on a `source_str` cell marks nothing (`==`
  compiles StrCmp at this concrete lane); a generic `==` would be
  cell identity for `Vec`, so `Source<T>.set` bumps unconditionally —
  the recorded asymmetry
  ([by-reference and nullable](../../docs/src/reference/by-reference-and-nullable.md)),
  pinned by twins on both sides.
* **the machine as mutations.** The todolist's verbs — `add_m`,
  `toggle_m`, `remove_m`, `answer_m` — are mutation functions: the multi-
  step writes (book a req, consume it, commit per kind) are VALUES biz
  composes with `store.set`. The answers stay DATA (the `(line, err)`
  pair); the timers stay OUT (mutations never touch the clock — the
  app books `tim_after` from the returned `Req`). The machine's
  counters (`next_todo$`, `next_req$`) are sources too: state lives
  in the store, and without a domain container there is nowhere else
  for state to live.
* **there is no domain container.** `World` is a bundle of HANDLES —
  the sources, the derived, the mutations — plus the store itself; it
  owns no rail, no flush, no recompute pass. The old `TodoStore`/
  `ProbeStore` domain-typed containers are gone (their machinery was
  the kernel all along; their handles are biz data now), and the law
  gate holds the tombstones: `TodoStore`, `Rail`, `Seen`, `Atom<`,
  `.refresh(` and friends must survive nowhere in biz.

**What came from tur**: pull-on-read
freshness (tur's model, the flush point dissolved entirely); the
generation rail (a cached derived is servable iff its recorded
generations still match); DISCOVERED deps (tur's tracker-stack shape —
the read records the edge); the in-flight cycle guard (returned:
discovered edges admit cycles); mutation atoms with the `{get,set}`
ctx (returned as the MutCtx — its rejection predates first-struct functions);
equality-skip on the `str` lane (type-directed `==`; the general lane
never skips); cells a store MATERIALIZES, never globals.

**What stayed rejected**, still: **live-props /
SubscriberGraph** per-element re-rendering (the `Val<T>` model,
rejected twice on purpose — the keyed diff does that job once per
turn); **`watch()`** and the watch-loop guard (reactive push callbacks
are reactivity, not state cells; the app's async facts are the host's
timer tags); **the multi-store** machinery (one app, one `Store`, one
KV — the split collapses); **families** (no tur precedent, no
job here — the per-row state IS the items list).

**The jotai/tur mapping**, honestly drawn:

| the ecosystem's shape | this store's shape |
|---|---|
| `atom(initial)` at module scope | `store.source(v)` — a handle biz holds in `World` (rut has no module state) |
| a derived atom's read graph, auto-tracked | the derive closure's `ctx.get` calls — discovered fresh every recompute |
| write → subscribers invalidate → recompute on next read | write bumps the gen; `store.get` recomputes at most once per write-set |
| an action / write function | `store.mutation(function (ctx, a) -> R)` — the machine's verbs |
| `atomWithStorage`-style effects / `watch` | nothing — the render is the only consumer, once per turn |
| `family(param)` keyed cells | rejected — the items list already keys rows by id |

**What the store is NOT** (the honest limits): there is no reactivity
beyond the read — no live props, no watchers, no fine-grained DOM
updates; a value is recomputed only when someone `get`s it. There are
no families, no second store, no subscriptions. The general lane
never equality-skips. And the kernel stays DECOUPLED — the store
imports no biz name; biz reaches it only through the two verbs and
its own handles (grep-enforced by the law gate's import set).

**4. The structure: the two-package law.** A real rut project is not
a flat handful of files — but sixteen per-concept manifests turned out
to be the wrong extreme too: rut's landed visibility is `export` or
file-private, so separate packages could not keep framework tables
private from each other, and the layering lived only in the law gate.
The redesign merges the tree into TWO packages, one directory, one
root file each ([loading](../../docs/src/reference/loading.md)) —
the framework's private
tables are private FOR REAL inside `ui`'s files, and the law
that remains is enforced by type visibility, not just by grep:

```
examples/05-todolist-web/
├── index.html  loader.js  gen/     the page shell (gitignored gen/)
├── web/                            the `web` host-row pkg
│   ├── rut.jsonc                    (rides no deps row): the embedder
│   └── src/index.rut                registers it in both lanes
├── src/                            the Rust host: state/pump, hosts,
│                                   backends (web + fake twin), mount
├── tests/                          the gates (95 tests, see Gates)
│   ├── store_probe/                the DOM-free probe spec (its own
│   │                               module dir: `import { .. } from "app"`
│   │                               — the app's ABI stays main + the doors)
└── rut/                            TWO packages, TWO manifests
    ├── ui/                         THE FRAMEWORK package
    │   ├── rut.jsonc               name = "ui" — src/index.rut IS the
    │   │                           barrel (the root needs no key)
    │   └── src/                    the FILE TREE (import edges only)
    │       ├── index.rut           the barrel: the law header + the
    │       │                       five re-export rows
    │       ├── store/index.rut     §1 the atom store kernel (Store,
    │       │                       Source/Derived/Mutation; the plumbing
    │       │                       private to the file)
    │       ├── widget/index.rut    §2 the Widget type + builders
    │       ├── lowering/index.rut  §3 the lowering table (pure)
    │       ├── diff/index.rut      §4 T1Root + the keyed diff
    │       └── components/index.rut §5 the component vocabulary
    └── biz/                        THE DOMAIN package AND the project
        │                           root (the ABI spec stays `app`)
        ├── rut.jsonc               name = "app"; `deps` ui
        └── src/                    the FILE TREE (import edges only)
            ├── index.rut           the barrel: the law header + the
            │                       re-export rows (`app` is the ABI)
            ├── domain/index.rut     Todo/Req + the machine's pure scans
            ├── row/index.rut        the shared view row (`world`
            │                        imports `@/row`)
            ├── world/index.rut      World (the handles bundle) + boot
            │                        (`app` imports `@/world`)
            └── app/index.rut        the app shell + the two view
                                     builders
```

* **one package, a file tree** (a file joins when an import names it,
  [project structure](../../docs/src/reference/project-structure.md)):
  each package's body is a FILE TREE — the root file is the barrel
  `src/index.rut` under the manifest, and an import edge names each
  child (`NAME.rut` probes first, then `NAME/index.rut`, inside
  `src/`). Cross-file references ride namespaces and imports
  (`import * as store from "@/store"` then `store.Source` — the
  barrel's re-exports shape what crosses), and the visibility
  tiers keep the framework's privates private for real: `export`
  crosses packages, `export(pkg)`/`public(pkg)` share inside the
  package, plain private stays
  in the declaring file — a name private to `store/index.rut` is
  visible to nothing outside it, not even ui's own `components`. The mirror
  (`src/mount.rs`) and the wasm lane (`loader.js`'s JSON path→source
  map) spell the same tree by hand, and `tests/mount_lane.rs` pins
  manifest-lane and mirror-lane binaries byte-identical through the tree.

* **the manifest route.** The native lane mounts the DIRECTORY:
  the Loader over `rut/biz` reads `rut/biz/rut.jsonc` and runs the
  [dependency-kinds](../../docs/src/reference/dependency-kinds.md) three
  passes (the deps walk — `ui` by its local path row, and through it
  compile) FOR REAL — the manifest, not a Rust function, is the package list.
  The tests use path-only dependency manifests over an empty offline
  depot (no committed dist mirror), so the gates never network.
* **both lanes, one closure.** The wasm lane keeps the run
  I/O-free (wasm hosts mount in memory), so `src/mount.rs` registers
  the same packages BY HAND — one `Mounted` per package in
  `mirror_pkgs`, keyed by the pkg's bare name (the registration scope
  IS the pkg name), everything `include_str!`/`include_bytes!`. The
  mirror is `rut/biz/rut.jsonc`'s mirror and
  nothing more; `tests/mount_lane.rs` (the P3 proof) pins both lanes
  to the same mounted-name set, host surface, and compiled binary.
  `web/` rides NO manifest path — both lanes offer it by hand
  (the embedder mounts what the closure uses: `web_pkg` over the
  include_str!'d source). `ui` is an ordinary linked package — every module
  links, and its generic exports instantiate owner-anchored (a
  consumer's `ctx.get<..>` request compiles into ui's unit, one row
  program-wide; the framework's private tables never leave it).
* **the import discipline** (acyclic, minimal, law-enforced —
  `tests/app_law.rs`): **biz imports `ui` and nothing else of the
  framework's guts** — exactly the store + the handle types + the
  event binding (`capture`), the widget type + mount/render/event, and
  the component constructors; the
  store's machinery is ui-private, so biz
  CANNOT name it even to import it, and the gate pins biz's
  import set as a SET EQUALITY. The old per-layer packages (`store/`,
  `t1/`, `components/`, `app/`) are merged, not gone: each is a
  SECTION of its package, and the app_law gate still holds the layer
  laws (components' vocabulary unchanged, the store standalone of
  biz, biz DOM-free).

**5. The host-boundary thinness law** (the widget framework's own
law). The crossings
carry elements (as opaque handles per
[opaque](../../docs/src/reference/opaque.md) and the
[value boundary](../../docs/src/reference/value-boundary.md)), strings, i64s and
bools — nothing else. No app names, no data shipping, no callbacks
across the boundary, no scheduler in the host. t1 is the law's proof
of strength: an entire widget system — diff, registry, lowering —
fits over the ten unchanged crossings, and the store kernel needs
NONE of them (its verbs never cross; the ui-side crossing users are
the mount and the patch, and biz itself spells exactly ONE crossing
name, `tim_after`). The host never grew an `ui_create_todo` or an
`ui_unlisten`.

**6. Idiomatic current rut.** Generic verbs over declared interfaces
(`Source<T>`'s head names `implement Readable, Writable` and
`Derived<T>`'s names `implement Readable`; `function get<T>(a: Readable) -> T`
dispatches through the interface — the store's whole trick),
shape-annotated call sites
(`ctx.get<[domain::Todo]>(items$.as_readable())` — the fork's
annotation law,
[functions, closures, generics](../../docs/src/reference/functions-closures-generics.md)),
first-struct functions as values
(`store.derive` / `store.mutation`
take function literals; `opaque::downcast` unwraps the erased program at the
trust boundary, [opaque](../../docs/src/reference/opaque.md)), literal structs (`World`,
`AppRoot`, `Todo`, `Req`, `Widget`), shared-cell containers (the
container crossing is NON-NULLABLE end to end: `opaque(AppRoot)` —
`opaque::downcast<AppRoot>` — nil-checked unwrap `let r: AppRoot = root`),
`?T` nilables, `when` match, f-strings, and
the two-package manifest tree — the medium-scale shape above. The
store's own verbs are ui-file-private: biz speaks `a.get()` /
`a.set(v)` / `m.run(arg)` on the handles, exactly as tur's atoms are
free-floating values.

## The two state machines, one container

`AppRoot` carries BOTH machines as fields: the
framework's `T1Root` (the patch state) and THE WORLD (the handles
bundle — the store, the atoms, the derived, the mutations, the event
wrappers). The draft and the note live IN the store as sources
(`draft$`, `note$` — they were always state). THE SUBJECT TABLES ARE
GONE — a row's event semantics ride the mutation its widget carries
(`capture(w.toggle_row, t.id)`), nothing to look up, nothing to
stale. A turn, end to end:

```
dom row   -> on_click / on_input -> t1_event  (the framework resolves
                                              the firing id to the
                                              widget's OWN mutation
                                              and runs it — the ONE
                                              write lane; the answer
                                              is the booking box)
timer row -> on_timer                         (answer_ev: the machine's
                                              answer + the note, one
                                              write lane)
           -> [tim_after(req)]               (when the box holds a Req)
           -> view(r)                        (PURE WIRING — static
                                              composition + reactive
                                              props; reads nothing)
           -> t1_render                      (THE RENDER DOOR: the
                                              deriveds resolve here —
                                              pull-on-read, at most
                                              once per write-set —
                                              then the ONE keyed diff)
```

There is no flush step — the old paint's `store.refresh()` line is
retired; freshness is the read's job now.

## Layout

| path | what |
|---|---|
| `rut/biz/rut.jsonc` | the root manifest — name `app`, deps `ui`; the file tree the native lane walks (`src/index.rut` is the barrel) |
| `rut/ui/rut.jsonc` | the framework manifest — name `ui`, no deps (the keyed table is the `map` primitive) |
| `web/src/index.rut` | the `web` crossing's `export host function` rows ([host functions](../../docs/src/reference/host-fns.md), scope = the pkg name) — the pkg dir sits flat at the example root, registered by hand in both lanes, verified both ways at boot |
| `rut/ui/src/index.rut` + `ui/src/*/index.rut` | the framework, one FILE TREE ([project structure](../../docs/src/reference/project-structure.md)): the barrel (law header + the five re-export rows); `store/` §1 the store kernel (the `Readable`/`Writable` interfaces, the handles, `Store` — the plumbing private to the file); `widget/` §2 the `Widget` type + fluent builders + the raw constructors; `lowering/` §3 the lowering table; `diff/` §4 `T1Root` + the keyed diff; `components/` §5 the component vocabulary |
| `rut/biz/src/index.rut` + `biz/src/*/index.rut` | the domain + app, one FILE TREE: the barrel (law header + the re-export rows, `app` the ABI); `domain/` `Todo`/`Req` + the pure scans; `row/` the shared view row; `world/` `World` + boot (it imports `@/row`); `app/` `AppRoot`/`main`/the event doors (`on_click`/`on_input`/`on_timer`)/`paint`/`view`, the list + row builders (it imports `@/world`) |
| `src/state.rs` | the turn law: the FIFO queue, the one pump, the re-entrancy guard (`events are queue, never stack`) |
| `src/hosts.rs` | the 10 registry bindings, written ONCE generic over the backend |
| `src/backend.rs` | the `DomBackend` seam both lanes implement |
| `src/web_dom.rs` | wasm32: web_sys bodies + the raw `rut_web_alloc/boot/pump/last_error` ABI |
| `src/fake_dom.rs` | the host twin: a HashMap element tree with the same semantics (appendChild moves) + a virtual timer clock |
| `src/host.rs` | the native page owner (boot/fire/advance/pump) |
| `src/mount.rs` | the run's mount — TWO LANES over one closure: `rut_native::load_dir_with` on `rut/biz` (native) and the per-package `mirror_pkgs` mirror (wasm); both offer the `web` pkg by hand (`web_pkg`) |
| `index.html` / `loader.js` | the page shell: a static `#app` root + ~50 lines of JS that fetch the biz module's tree and hand it over as a JSON path→source map (the package's file set, mirrored); the stylesheet keys ONLY lowered tokens |
| `gen/` | wasm-bindgen's generated browser glue (gitignored) — produced by the build recipe below, never committed |
| `tests/store.rs` | the store's laws, DOM-free over `tests/store_probe/` (18: the 9 machine laws + the 8 atom twins + the foreign-container guard) |
| `tests/todolist_app.rs` | the twin gate: 18 scripted runs asserting the tree AND the turn order on the lowered DOM |
| `tests/t1_lowering.rs` / `tests/t1_diff.rs` | the framework's bed: 14 lowering snapshots + 18 diff/lifecycle/trap tests (32) |
| `tests/app_law.rs` | **the grep gate**: reads the biz FILE TREE (every mounted file) and fails loud if biz ever sinks to the DOM's vocabulary or names a retired store API (4 tests) |
| `tests/host_surface.rs` | the crossing + trap matrix (22 tests) |
| `tests/mount_lane.rs` | the P3 proof: manifest lane == mirror lane, byte-identical (1 test) |
| `tests/e2e-browser.mjs` | the through-the-artifact gate (see Gates) — plain node tier + real-browser tier |

## The surface (`web/src/index.rut`)

`ui_get` · `ui_create` · `ui_set_text` · `ui_attr` · `ui_append` ·
`ui_remove` · `ui_clear` · `ui_set_input_value` · `ui_listen` ·
`tim_after`

Trap shapes (all tested in `tests/host_surface.rs`): loud unknown id
(`web::ui_get: no element '#x'` — a wiring bug is loud, never a rut
optional); kind mismatch naming both sides (`boundary: got \`ul\`
where \`HtmlInputElement\` binds`); DOM exceptions carried verbatim;
the re-entrancy guard; the [host-function](../../docs/src/reference/host-fns.md) boot panics both ways; stale
listener ids as host drift.

**Recorded deviations from the original survey's 11 rows** (not
re-litigated):

* `ui_input_value(el) -> str` is absent — the engine's verified-return
  table cannot bind a `-> str` host function today. Input values are
  **event-carried** instead: every event row on an input carries its
  current value as `detail` (thinner anyway — the thinness law's own
  spirit). The fix is an engine change (the MENU).
* event rows carry no key — the original survey's `keydown`/Enter
  shape has no carrier; the app gates the empty draft client-side and
  uses the button's click.
* `on_event` grew a **leading container param**: rut has no mutable
  module state, so the boot turn's returned opaque crosses back on
  every turn.
* `on_event` grew the **offer-err return**: the machine's `answer`
  lines split into the `(line, err)` pair — a commit is `(line, "")`,
  a rejection or a lost id is `("", why)` — and the app surfaces the
  why through `(?opaque, str)`'s err channel instead of pretending
  every answer succeeded.
* the listener registry is a plain `map<str, Ev>` row — the crossed
  listener id resolves to the widget's own event wiring; the app holds
  no second dispatch table.

## Gates

The test story has three lanes, all wired to run from one command:

```sh
cargo test -p todolist-web      # the twin + the law (95 tests)
node tests/e2e-browser.mjs      # the artifact (from examples/05-todolist-web)
```

**Lane 1 — the twin (the real gate, always on).** `cargo test -p
todolist-web`, 95 tests over the SAME sources the browser runs (the
manifest run's subgraphs and the app run's mount of `rut/` for
real):

* **the framework's bed (32)** — 14 lowering snapshots pinning every
  kind and variant to its exact tag/token/attr tree (the lowering
  table as a test), and 18 diff/lifecycle/trap tests through the
  twin's handles: an unchanged render mints zero nodes, a toggle
  patches one token, a keyed reorder preserves element identity and
  listener ids, retirement tracks live ids only, stale fire = the
  loud trap with the page surviving.
* **the app runs (18)** — scripted twin runs asserting the
  tree, the counts line EXACT every turn (through the `counts$`
  derivation's pull-on-read), deadline-then-sequence commits
  (deadline order ACROSS kinds on the virtual clock), the client
  gate, duplicate rejects, lost ids, the stale-listener trap
  re-pointed at the registry, the re-entrancy guard, the offer-err
  soft-fail containment.
* **the store (17)** — the machine's laws DOM-free (a request never
  touches the list; a rejected title is an answer; latencies differ
  per kind) plus the 8 ATOM TWINS, third shape: pull-on-read
  freshness (a get after a write-set recomputes exactly once; two
  writes before one get still cost one recompute; NO flush exists);
  staleness is per DISCOVERED dep (write `draft$` → `counts$` does
  not recompute; `atom_deps` pins counts$'s edges to exactly its
  reads); the str lane's content-skip marks nothing and the vec lane
  never skips; the counts line is derived and the status line reads
  it; deriveds recompute upstream first and feed downstream FRESH;
  an upstream-only recompute still refreshes downstream; a discovered
  cycle dies loud.
* **the grep gate (4)** — `tests/app_law.rs` reads the biz module
  TREE (every mounted file, whole-text) and fails LOUD: the import set is exactly the two-package
  vocabulary (the store's public names + the widget type +
  `t1_mount`/`t1_render`/`t1_event` + `capture` + the component constructors +
  `web`'s ONE crossing `tim_after`) with per-name pins; no `Node`, no
  `ui_`, no struct writes, no tag literals or DOM method names (whole
  file, comments included, no whitelist); the widgets are the whole
  UI story and PULL is the freshness (one `t1_render(`, no `refresh`
  anywhere in biz, the view reads and never writes); and the
  machinery tombstones — `TodoStore`, `Rail`, `Seen`, `Atom<`,
  `.refresh(` and friends survive nowhere in biz.
* **the crossing matrix (22) + the lane pin (1)** — the trap shapes,
  and `mount_lane.rs`: both lanes, same mounted-name set, same host
  surface, BYTE-IDENTICAL binaries.

**Lane 2 — the node tier (always once the artifact exists).**
`tests/e2e-browser.mjs` tier 1: builds nothing silently and skips
nothing silently — it builds the wasm if missing (loud-fail with the
exact command if it cannot), runs the real wasm-bindgen CLI
(version-matched to Cargo.lock), then drives the REAL artifact + REAL
glue through the loader's own ABI sequence (import glue → `default()`
→ `initSync()` → `alloc` → write → `boot` → `last_error`) on a
~60-line fake DOM: the full scripted run, headless, no browser
needed. Missing artifact or CLI → exit 1 with the exact build
command.

**Lane 3 — the browser tier (when a browser + driver exist).**
Tier 2 of the same script: the glue generated into `gen/` exactly as
the manual recipe says, the dir served over http, Firefox headless via
raw WebDriver HTTP (no npm deps), the same run typed and clicked
on the live DOM. `gen/` is gitignored, so nothing is cleaned up
afterwards — the tree stays at HEAD-clean and the page keeps working
locally. Missing binaries = loud skip with the manual recipe (exit
0); a failed check = exit 1. Both tiers share one `runSession`, so
the browser never drifts from the twin's story; only the selector
adapters know the DOM shape (committed rows are `#list .t1-row` with
child order 0=mark 1=title 2=del, a check's state is the
`t1-check--on/--off` token, a pending line is `span.t1-text--pending`).

## Running in a browser (manual)

```sh
cd examples/05-todolist-web
cargo build -p todolist-web --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir gen --out-name web_host \
  ../../target/wasm32-unknown-unknown/release/todolist_web.wasm
python3 -m http.server        # then open http://localhost:8000/
```

Demo-day shortcut — the same serve plus a **Cloudflare QUICK tunnel**
for the room (`node scripts/dev-channel.mjs`, zero npm deps):

```sh
node scripts/dev-channel.mjs  # preflights (or loudly builds) the gen/ glue,
                              # serves this dir on :8000, and prints a
                              # throwaway https://<random>.trycloudflare.com
                              # URL (needs `cloudflared` on PATH; Ctrl+C
                              # tears down server + tunnel together)
```

**When the tunnel 404s everybody**: cloudflared dials Cloudflare's
edge on TCP/UDP **7844**; on a network that lets it reach only one
argotunnel region, the tunnel *registers* but the edge routes no
request to it — every visit is a bare empty 404, and `total_requests`
in the metrics (`127.0.0.1:20242/metrics`) counts only `/health`
probes. cloudflared's own connectivity pre-check prints the tell
(`SUMMARY: Environment has critical failures`). `--protocol http2`
does not help (same port). The durable shape is Pages — the page IS
static (loader.js fetches the rut sources at runtime), so:

```sh
npx wrangler pages project create rut-todolist --production-branch main
npx wrangler pages deploy . --project-name rut-todolist --branch main
# → https://rut-todolist.pages.dev
```

`--out-name web_host` is load-bearing: `loader.js` imports
`./gen/web_host.js`, and the generated glue fetches
`./web_host_bg.wasm` relative to ITSELF, so the subdir pair stays
consistent. The CLI version must match the crate's wasm-bindgen (see
Cargo.lock; wasm-pack's fetched install works). `gen/` is gitignored,
so the build never dirties the tree — no cleanup chore, and a stale
glue just gets overwritten by the next build.

**What you'll see**: an indigo Add button beside a focused field under
"rut — the `web::` host surface". Type a title — the status line
echoes the typing (`... — typing 'milk'`), and the counts never move
(the draft$ cell is not a counts$ dep). Press Add — an italic
`... milk` pending line paints immediately, the counts line flips to
`1 in flight` (the reqs$ write through the derivation), and the field
clears; ~400 ms later the committed row replaces it — a checkbox, the
title, a quiet `del`, and `1 open | 0 done | 0 in flight`. Add a
second while the first flies — both pend, both commit in book order.
Toggle a row — its title goes italic for ~250 ms (the variant patch),
then the check fills indigo, the glyph slides in, and the title
strikes through (the `--on` + `--done` tokens; the flip animates
because the keyed diff kept the node alive). Remove a row — gone in
~120 ms, order preserved. Add with an empty field — `type a title
first`, no request booked. Duplicate titles commit as a REJECT answer:
`rejected 'milk' — already on the list`. Every one of those status
lines is the derived counts recomputing once per write-set, on read.

Without the glue, `loader.js` fails loud with exactly the commands
above. `node tests/e2e-browser.mjs` is the automated gate over the
same steps.
