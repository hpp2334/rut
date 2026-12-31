# The playground

The playground is the zero-install way to run rut: the whole engine —
frontend, compiler, core-wasm backend, the `rut-wasmi` engine, the
`rut_runtime.wasm` artifact, and fixed provider-bearing package zips —
compiled to WebAssembly inside one `rut-wasm` outer module and served as
a static page. It is deployed at
**<https://playground.rut.hpp2334.com>**.

## The layout

- **Case list** — prepared programs, ordered the way the repo's own
  gate runs them: algorithms first (sieve, quicksort, matrix multiply),
  then language-surface tours (structs, closures & generics, records,
  literals, checked arithmetic, string views, bytes, opaque, when, maps &
  sets, type aliases), then memory shapes (node cycle, tree, weak
  cache).
- **Editor** — the case's source, live-editable. The cases are read
  from the same `.rut` files the repository's native test gate
  compiles and runs, so what you edit is the real corpus, not a copy.
- **Output / AST / WASM panes** — every run shows the program's real
  output plus the two compile views: the flattened AST JSON and the
  structured wasm dump (functions, imports, exports, offers, demands,
  table/static sizes — never an instruction listing). `rut dump <file>`
  prints the same structures from the CLI.
- **Budget control** — fuel is **off by default** (a run passes `0n`,
  the ABI's uncapped encoding; an explicit run is uncapped, and a
  non-terminating program freezes the tab — that is what uncapped
  means). The checkbox arms the fuel box (checkpoint units; the heap
  box defaults to 4 MiB): a run that exhausts its fuel returns a
  terminal `OutOfFuel` trap and resets the session — there is no frame
  to resume; press Run again for a fresh budget. Auto-runs (case
  selection, edits) keep an internal watchdog slice so a stray loop
  trips the trap instead of freezing the page.
- **Pending work** — when a program waits on a timer or a browser
  `fetch`, the result reports `pending: true` and a `nextDeadline`
  (absolute `Date.now()` epoch milliseconds as a decimal string). The
  page schedules a later `resume()` at that deadline and listens for
  the engine's wake callback when a fetch promise resolves — never a
  synchronous re-entry. Switching cases calls `abandon()` to cancel
  pending work gracefully.

## No silent fallback

The page probes the wasm artifact at boot. If the engine or the
syntax-highlighting module is missing or invalid, you get a full-page
error naming the exact build command — the panes never mount in a
degraded mode. On the deployed site this never happens; when you run a
local build (below), the preflight exists so a stale artifact cannot
masquerade as a working playground.

Package story: the runnable offers (`ink`, `http`, `flow`, `json`) come
from fixed source zips (carrying provider artifacts where the package
declares them) embedded in `rut-wasm/build.rs` (`embed_zip` over
`pkgs/*/rut`); the demo's LSP dependency pins
(under `demo/src/lsp/`) feed only the editor's analysis store and
never the `RutEngine` ([the browser wasm engine](../reference/browser.md)).
Additional packages mount at runtime with `mount_package(zipBytes)`;
source-only zips whose manifest declares host rows without provider
artifacts are rejected loudly.

## Running it locally

```sh
cd demo
npm install
npm run build:wasm   # builds rut.wasm + rut-lsp.wasm, copies to public/
npm run dev          # http://localhost:8080 with live reload
```

Other lanes:

```sh
npm run build        # static build into dist/
npm run smoke        # headless gate: every case really runs
npm run dev:channel  # dev server + a throwaway public https URL for demos
```

The corpus itself is documented in
[the playground corpus](../examples/playground-corpus.md), with the
bigger end-to-end projects under [Examples](../examples/index.md).
