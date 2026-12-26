# rut-vscode

VS Code support for the [rut](https://rut.hpp2334.com) language: grammar
highlighting (TextMate + semantic tokens), diagnostics, the
document-symbol outline, hover, completions (with auto-import), quick
fixes (auto-import), go-to-definition (plus type definition),
references, rename, inlay hints, and signature help — powered by the
language core running **as an in-process wasm module**. No server
process, no per-platform binaries: one `rut-lsp.wasm` serves every
platform. The extension also injects a read-only filesystem capability
so the crate's own dep walk can read your project's `rut.jsonc`: path
deps mount from anywhere on disk and url deps mount from the global dep
store (`rut install`'s) — the editor itself NEVER fetches and NEVER
writes — and the manifest gets schema-validated hovers.

## Try it

```sh
cd integrations/vscode-extension
npm install
npm run build:wasm    # wasm-pack build crates/rut-lsp-wasm, then assemble
                      # the package (JS face + .d.ts) into crates/rut-lsp-wasm/pkg/
npm run compile       # esbuild bundle -> out/extension.js
```

Then open this folder in VS Code and press **F5** (_Run Extension_) — or
copy the folder into `~/.vscode/extensions`. Open any `.rut` file.

- Without the wasm module the TextMate grammar still colors comments,
  strings, numbers, and keywords; an info message explains how to build
  it (`npm run build:wasm`).

## How it runs

`crates/rut-lsp-wasm` exposes the language core as a wasm-bindgen
module (the `RutLsp` struct — the `rut-wasm` engine pattern). The crate
owns the whole ABI face: `js/index.js` parses the envelopes and
`js/index.d.ts` declares every shape, assembled into the wasm-pack
package (`pkg/index.js` + `pkg/index.d.ts`) by `build:wasm`. The
extension imports that package and declares **no** LSP shapes of its
own — `src/wasm.ts` is a re-export, and `src/extension.ts` only maps
the values onto `vscode.*` while registering semantic tokens,
diagnostics, symbols, hover, completion, definition, type-definition,
references, rename, inlay-hint, and signature-help providers against
`vscode.languages`. The rename's write lane is the host's: the core
answers the edit rows plus the declaration's existing spelling (or a
one-line refusal), and the extension verifies each target and returns
the one `WorkspaceEdit` — no entry in the crate writes. There is no
JSON-RPC and no language-client dependency — the module's results
are already LSP values, serialized by serde_json. The workspace is
indexed with `workspace.findFiles` and pushed into the module
(`index_file(uri, src, pkg?)` — the package name rides the push
whenever a manifest names the file's folder; the same scan the CLI's
own lanes bound).

The dep walk lives in the crate too, behind the actor ABI: the
extension injects a **read-only host environment** (`src/env.ts` —
`read`/`readDir`/`isDir`/`notify` over `node:fs` sync calls plus the
optional clock `wakeAfter`, plain `setTimeout`; no write, no delete,
no fetch, and no business callback exists on the capability) and
reloads the **actor-owned deps** (`reloadDeps` — the core's own
event loop defers under its 200ms window, coalesces, and wakes
itself through the injected clock). Each walk runs every workspace
root: the root `rut.lock` feeds the pin ledger and the
root `rut.jsonc`'s rows mount — path deps from their directories,
url deps from the global dep store (`$RUT_HOME/deps/<name>@<sha256[:16]>`,
the same address `rut install` publishes to) when its `meta.json`
vouches the lock pin. A cold or drifted store is ONE hint per dep
naming `rut install` (the rust-analyzer contract); the extension's
whole dep lane is watchers + `reloadDeps()`.

The language core is TWO crates: `crates/rut-lsp` holds the queries
(`analysis`, `hover`, `completion`, `definition`, `check`, …) plus the
actor event loop, and `crates/rut-lsp-wasm` is the face — one exported
`RutLsp` struct whose every method delegates onto the core's `Lsp`
handle. A feature lands on the editor face as soon as it lands on the
core: wiring one delegation method into the face's `src/lib.rs` is the
whole step. Other editors have no first-party face today (see
[`../README.md`](../README.md)).

## Files and packages — src/index.rut

A rut package is a file set reached from its barrel: `src/index.rut`
(under the package's `src/` shell) is the root, and **a file joins the
package when an import edge names it** — `NAME.rut` probes first, then
`NAME/index.rut` (both spellings present is the loader's loud
ambiguity, mirrored as a one-time hint); `export { .. } from "…"` is
the re-export spelling. The extension rides the same model:

- The **workspace scan** stamps every `.rut` under its owning
  project's `src/` shell with its record relative to that shell (the
  wasm indexes it via `indexFile(uri, src, pkg?, file?)` — `file` is
  the record, the key derives from it) — a nested package's own
  manifest keeps it out of the parent's tree.
- The **dep walk** (in the crate, over the injected env) mounts each
  path dep's file set by walking its import edges outward from the
  barrel (the wasm parses; the walk only reads the files the edges
  name, probing `NAME.rut` then `NAME/index.rut` per specifier,
  inside the package's `src/` shell), so
  hover/completion see edge-carrying deps.
- **Completion** reads the edges: `import { ⏐` offers the target's
  exported names (re-exports with their "re-export of …" detail and
  namespaces included, trigger key `{`), and — inside a package's own
  file — `modname::` / `modname.` offers that namespace's members by
  visibility tier (`export`/`export(pkg)`/private, the compiler's
  predicate).
- **Specifier completion**: typing inside `from "…"` offers the
  package's own files and directories (`@/`, `./`, `../` — a
  `NAME.rut` and a directory holding `index.rut` both offer `NAME`,
  offered once when both spellings exist) plus, behind a bare prefix,
  the manifest's direct deps and `builtin`. The candidates come off
  the world's stamped records — no disk probing, no `existsSync`.
- **Hover** renders import edges (`imported from "…"`, `re-exported
  from "…"`, the namespace spelling) and resolves a specifier string
  to its target file.

## Nested projects — one folder, several rut projects

A workspace folder does not have to BE a rut project. Discovery
answers a SET: every `rut.jsonc` under the folders (the source scan's
own ignore set — `target/`, `node_modules/`, `.git/`, and dot-dirs
are never projects) is a discovered project, at any nesting depth,
and each file belongs to the NEAREST enclosing manifest dir. Every
discovered project joins the dep walk's roots (`reloadDeps` passes
the workspace folders union the discovered projects — the actor
loops roots, the collection dedupes first-mount-wins), so a nested
project's path and url deps mount exactly like a folder-root
project's always did. Diagnostics stay per-project: an open doc's
check lane compiles its OWN package, and a manifest created
mid-session joins the root set on the next tick (the `**/rut.jsonc`
watcher invalidates the discovery cache before reloading).
Cross-project name visibility in the editor follows the multi-root
semantics unchanged.

## Semantic diagnostics — the check lane

Diagnostics are two lanes merged, one engine
(`crates/rut-lsp/src/feature/check.rs`):

- **Parse lane** (always): the lexer + parser diags for the open
  document — a syntax error squiggles the moment it is written.
- **Check lane** (when a package graph assembles): the compiler's own
  checker runs over the document's package and its dep closure, so
  type errors surface in the editor — `checked = true;` (bool into a
  `str` binding), a record literal missing a field, an arity mistake —
  at the same site `rut run` reports them. The document's package is
  known from its stamps: a file the workspace scan stamped into its
  owning project (the barrel or any file an import named) or a dep
  file opened for editing (the dep walk).
  Diags map back through the graph's file stamps — each squiggle
  lands in the file that owns it, and a span that names no open
  document never lights up anywhere. The merge with the parse set
  dedupes true duplicates only; a distinct site is never collapsed.

No package context — a stray file under no manifest, a `.rut`
outside any package's `src/` shell — keeps today's parse-only
diagnostics. The check lane never
makes an editor worse than the compiler-less lane it extends.

## Rename — F2

F2 runs the walk's own edit set: the same reference scan that answers
Find All References, with the declaration included. A target renames
iff every spelling the language gives it is a site the walk answers —
locals, params, free functions, type declarations, module consts, fields, enum
members, and body methods no interface contract names. `mod` edges,
interface signatures, contract-named methods, and anything declared in
the prelude or a dependency are refused with a one-line reason in the
rename box. `prepareRename` answers the caret's own ident, so a use
leaf renames from the leaf and proposes the declaration's spelling as
the placeholder.

The write lane is the host's: the core answers the edit rows plus the
declaration's existing spelling, the extension opens each target,
verifies its current text still spells the old name (one drift aborts
the whole rename — the preview is the human gate), and returns one
`WorkspaceEdit`; nothing in the crate writes.

## Deps — the crate's read-only walk, the editor's store

The dep lane is the crate's, not the extension's: after the workspace
scan the extension reloads the deps through the actor-owned walk
(`rut.reloadDeps(roots)` — the core defers under its own debounce
window and coalesces), and one
walk per window runs every root — the workspace folders union the
discovered nested projects — the wasm
parses the root `rut.jsonc` and its whole dep closure over the
injected read-only env, mounting everything into the same defs store
the scan fills. The extension NEVER fetches and NEVER writes: the
capability it injects (`src/env.ts` — sync `read`/`readDir`/`isDir`
plus a `notify` hint lane and the `wakeAfter` clock) has no write, no
delete, and no fetch on it, by construction.

- **Path deps** (`"gadgets": { "path": "../gadgets" }`) resolve
  against the manifest's directory — **a dep outside the workspace
  folder mounts like any other** (the real gap a plain workspace scan
  can never close). The walk recurses transitively, cycle-safe, under
  the crate's depth/file budgets; every indexed source keeps its real
  on-disk path, so F12 jumps land in the dep's file.
- **Url deps** (`"flow": { "url": "…" }`) mount from the **global
  dep store** — `$RUT_HOME/deps/<name>@<sha256[:16]>/`, the same
  address `rut install` publishes to (the wasm sandbox cannot read
  env vars, so its store spelling arrives relative and the env adapter
  anchors it at the real `$RUT_HOME`/`~/.rut`). A dir whose
  `meta.json` vouches the `rut.lock` pin mounts through the same dir
  lanes path deps use — its `unpack/` tree, embedded
  `deps/<identity>/` groups included, so `sse` brings its `http` and
  `futures` deps along with zero manifest rows of your own. First mount
  wins: a name your manifest (or an earlier group) already mounted
  never re-mounts from a ride-along.
- **The pin is law at the mount door**: the pin's only source is the
  walk root's `rut.lock`, and a reader never re-hashes the artifact —
  the store dir's `meta.json` (written at install time, the only hash
  pass) must vouch the pin. Absent, unpinned, or drifted is ONE hint
  per dep naming `rut install` (the rust-analyzer contract: the
  editor points at the tool that owns the fix), plus a `missing` row
  in the walk's answer. No silent wrong mount, no network, ever.
- **Packages mount like the loader runs**: a dep package's file set
  is the reachability closure of its import edges from the barrel
  (`src/index.rut`) — each specifier probes `NAME.rut` then
  `NAME/index.rut`, inside the package's `src/` shell — so
  `import { Column } from "gadgets"` completes (the barrel's
  re-exports included), hovers its origin, and jumps; an import edge
  hovers its target file and clause; and after `modname::` /
  `modname.` in a package's own file the namespace's members
  complete by visibility tier. The wasm parses every file the scan
  pushes (`indexFile(uri, src, pkg?, file?)` carries the record) —
  the env only moves bytes. `**/index.rut` watchers re-mount a moved
  tree.
- **Ctrl+click walks the whole import into the dep** — the
  specifier opens its target file, an imported name resolves through
  the re-export chains to its declaring file: path deps in their
  on-disk sources, url deps in the store's `unpack/` tree under
  `$RUT_HOME` — indexed through the same lane path deps use, over
  `file://` uris — no virtual `bundle:` documents. The bare dep name
  opens the dep's barrel at the top (the unpacked `index.rut`), a
  namespace segment lands on its re-export row, the leaf on its
  declaration — `flow` → the unpacked barrel,
  `Flow` → the `export struct Flow` line; `layout` → the
  `export * as layout from "./layout";` row, `Column` → the child
  file's struct.
  Own-package names ride the same lanes keyed on the doc's place in
  its package: a namespace import opens the target file, interior
  segments land on their namespace re-export rows, and the leaf
  jumps through the re-export chain — with `import { ⏐ } from`
  offering the target's exported names by visibility tier. A
  specifier string is clickable too: ctrl+click opens the target
  file (`NAME/index.rut`, or the file-form `NAME.rut`) at its top.
- **No project-local scratch**: the walk never writes beside your
  project (the old `.rut/deps/` extraction trees are gone; the
  editor-side `.rut/` writer no longer exists). What `rut run` may
  leave under `.rut/unpacked/` is the CLI's own scratch — keep `.rut/`
  in your project's `.gitignore`.
- The manifest and its dep tables re-walk on change
  (`**/rut.jsonc` and `**/index.rut` watchers, debounced by the core's
  own clock), a workspace-folder change restarts the whole index, and
  the `rut.reindexDeps` palette command reloads the deps on demand —
  the extension's whole dep lane is watchers + `reloadDeps()`. When
  a reload's promise resolves the dep world moved, so every open
  document re-schedules its analysis (open diagnostics may have
  changed).
- **One engine, one face** — the dep tables
  (`crates/rut-lsp/src/load/manifest.rs`) are the CLI's own parsers and the
  walk (`crates/rut-lsp/src/load/dep_walk.rs`) is the core's; the
  extension injects the read-only capability and surfaces the hints,
  nothing more.
- Auto-import completions offer foreign exported names with the
  `import { Name } from "@/…";` insert (`additionalTextEdits`) and sort after the
  locals (`sortText`) — accepting an item never ungates members, the
  engine's law; the extension only maps the edits through. The tier
  is gated to the open document's DIRECT deps: the walk stamps the
  root manifest's rows into the core when it parses them, and a
  transitive-only dep never offers — the compiler's
  closure check refuses an import of a mounted-but-undeclared package,
  so completing one would write a D5 error. The core prelude rides
  every chain as the ambient dep lane (the other packages mount as
  ordinary manifest deps). The bare list itself stays
  honest: the document's own decls, the ambient primitive rows, and
  the names the document already imports — everything else
  lives on this tier only. Annotation positions (`let x: ⏐`,
  `id: u⏐`, `-> T⏐`) get the type tier — primitives +
  document/imported types + the auto-import tier's TYPE rows (a
  foreign exported type matching the prefix, with the same
  `import { Name } from "@/…";` insert) — no keywords, functions, or locals. The same
  offer answers a Quick Fix: the unresolved name under the caret
  offers the import edge that binds it as a `quickfix` code action
  (`codeActions`) — one action per exact-label row, the edit keyed at
  the asking document, the same direct-dep gate the completions ride.
  `{` is a trigger key for the clause (`import { ⏐ } from "flow"`).
- `rut.jsonc` is schema-validated (`schemas/rut.manifest.schema.json`,
  contributed via `jsonValidation`): every field's `description` is the
  hover in the jsonc editor.

## Packaging

```sh
npm run release        # the one lane: preflight → build:wasm (wasm-pack)
                       # → gates (grammar corpus + through-wasm e2e + the
                       # skip-tolerant host suite) → vsce package →
                       # byte-verify the wasm inside the vsix
npm run package        # just compile + vsce package (no gates)
code --install-extension rut-vscode-<version>.vsix
```

`release` packs whatever `package.json` says — it never bumps the
version and never touches git; a bump is a deliberate act:
`npm version X.Y.Z --no-git-tag-version` first. It warns before
overwriting an existing vsix, byte-verifies that the wasm inside the
package is the gated `bin/rut-lsp.wasm`, and reports older
`rut-vscode-*.vsix` files without deleting them.
`npm run release -- --dry-run` runs the build and the gates, then stops
before packing.

## How highlighting splits

| Layer           | What                                                                                                                                                                                                                                                                                                                             | Where                          |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------ |
| TextMate        | comments, strings (incl. `r"…"`, `f"…"`, and the hash-leveled multi-line forms `r#"…"#` / `f#"…"#` — the `#` run sets the level via a begin/end backreference), numbers + suffixes, keywords (incl. contextual `type`/`offer`/`primitive`), primitives (`str`/`bytes`), `opaque`, nullable `?`, operators — instant, no analysis | `syntaxes/rut.tmLanguage.json` |
| Semantic tokens | identifier structs: functions, methods, types, primitives, params, fields, enum members — exact, incl. f-string holes                                                                                                                                                                                                            | `crates/rut-lsp` (`doc/`)      |

VS Code merges both: semantic tokens override the grammar inside their
ranges. The `semanticTokenScopes` contribution maps the legend onto theme
scopes so stock themes color everything out of the box.

## Tests

```sh
npm test               # biome (format + lint) + typecheck + grammar corpus +
                       # through-wasm e2e + Extension Host run
npm run lint           # biome check: 4-space formatting + the recommended
                       # lint set (biome.json; syntaxes/ and schemas/ excluded)
npm run format         # biome check --write
npm run typecheck      # tsc --noEmit: the hosts against the crate's .d.ts
npm run test:units     # the workspace scan's pure tier: discovery's
                       # merge + ownership + the src/ shell, compiled
                       # straight from src/ under plain node — the
                       # multi-project pins (sibling manifests, a root
                       # manifest beside nested ones, the folder bound)
npm run test:grammar   # standalone TextMate gate: the grammar asserted over
                       # the repo corpus (rut/ + examples/ + demo/ +
                       # benches/workloads/) via vscode-textmate/oniguruma —
                       # no wasm, no VS Code needed (M1-M8 lock)
npm run test:e2e       # through-wasm e2e gate: the SHIPPED bin/rut-lsp.wasm
                       # driven through the extension's own ABI binding
                       # (the crate's js face, bundled to out/wasm.js) over the full
                       # corpus — zero false diagnostics — plus per-feature
                       # smokes through the artifact: hover/completion
                       # (?T alias, ?Circle member resolution, bare
                       # ambient-vocabulary completion, the
                       # by-reference-and-nullable diagnostic),
                       # definition + typeDefinition
                       # (within-file / cross-file / stdlib), inlay type +
                       # param hints, references (shadow-aware + the
                       # cross-file reverse edge), signature help
                       # (verbatim signature, active slot, mismatch -> no
                       # help), the dep clicks — a url dep's
                       # store-mounted leaf + pkg head, a path dep's
                       # namespace middle segment + child-file leaf — and
                       # the check lane: a stamped doc's package compiles
                       # with its dep closure and the checker's type
                       # errors publish (assignment mismatch + missing
                       # field, each on its own line), while an unstamped
                       # doc stays parse-only clean; the wire-shape block
                       # asserts every envelope's key set against the
                       # crate's index.d.ts (the runtime half of the ABI
                       # contract that tsc cannot see).
                       # Needs bin/rut-lsp.wasm (npm run
                       # build:wasm); runs headless in plain node
npm run test:host      # the Extension Host run (needs `code` on PATH and
                       # bin/rut-lsp.wasm built); SKIPS LOUDLY (exit 0) on
                       # machines without VS Code — a skip is a skip, the
                       # two other gates still ran
```

`test/fixtures/symbols/` is a current-grammar sample module dir (a
[struct](../../docs/src/reference/structs.md), a [type
alias](../../docs/src/reference/type-aliases.md) + `requires` bound,
a [nullable](../../docs/src/reference/by-reference-and-nullable.md) `?T`,
primitive `str`/`bytes`, an
[opaque](../../docs/src/reference/opaque.md)): the e2e gate analyzes it
through the shipped wasm and hovers its alias; the host suite reads the
same symbols and semantic tokens on machines with `code`.

`test/fixtures/dep-walk/` is the manifest-deps fixture the host suite
renders: a workspace whose path dep (`outside/gadgets`) lives OUTSIDE
the folder boundary, plus a url dep pinned by the rendered `rut.lock`
— the cold-store refusal (one hint naming `rut install`), the
store-hit mount (a dep dir published under a temp `$RUT_HOME`, its
meta vouching the lock pin), and the auto-import insert all assert
there (needs `code`; the lane skips loudly without it).

`test/fixtures/nested/` is the multi-project fixture the host suite
renders: a folder root with NO manifest carrying nested projects
(`connector/`, `sibling/`, plus the same-name `twin/` and the
ignored `target/` trap) over a shared `ink` path dep — the y-squiggle
and the `log.info` hover answer in EACH project's doc, the identical
locals define into their own files, and a project created
mid-session joins the walk (needs `code`; the lane skips loudly
without it). The pure path math behind it is pinned without VS Code
by `npm run test:units`.

The wasm module itself is gated by the lanes above: the grammar
corpus, the through-wasm e2e, and the skip-tolerant host suite —
`npm test` and the `release` lane run all three, and every
wasm-facing assertion drives the shipped `bin/rut-lsp.wasm`.
