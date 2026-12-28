# rut demo page

The wasm playground for the rut language — see
[the book](../docs/src/README.md): pick a prepared case or edit your own,
run it, and inspect **Output / AST / Wasm**. Runs execute the compiled
guest core wasm + `rut_runtime.wasm` under wasmi inside one
`rut-wasm` wasm-bindgen outer module; host rows are manifest-declared
provider artifacts, and browser capabilities (`browser:console`,
`browser:fetch`) are implemented by the outer module.

## Quickstart

```
cd demo
npm install
npm run build:wasm  # builds BOTH artifacts (rut.wasm + rut-lsp.wasm) and copies them to public/
npm run dev         # http://localhost:8080 (dev server; react-refresh lives only here)
npm run dev:channel # dev server + a throwaway https://<random>.trycloudflare.com URL for the room
                    # (Cloudflare QUICK tunnel: no account, no config; needs `cloudflared` on PATH)
npm run build       # -> dist/ (static; ships both wasm artifacts + the e2e harness page)
npm run typecheck   # tsc --noEmit over the page types and the pinned wasm contract
npm run smoke       # headless gate: every case really runs, no browser
npm run e2e         # self-serving browser acceptance (builds wasm + page, drives e2e.html)
```

`dev`/`build` preflight the artifacts (loud, name the exact build
command); `build:wasm` copies them with the same curated loud-fail.

## Modes

- **wasm mode (live)**: the page probes `GET /rut.wasm` at boot —
  `npm run build:wasm` drops the artifact at `public/rut.wasm`, and the
  page runs real `compile`/`run`/`resume`/`abandon` calls through the
  wasm-bindgen `RutEngine` of `crates/rut-wasm` (see
  `src/wasm/rut-api.d.ts` and `crates/rut-wasm/src/lib.rs`).
- **error mode**: there is no preview fallback. A missing/invalid
  artifact boots a full-page panel naming the exact `npm run build:wasm`
  command; the panes never mount. The same law covers the highlight
  artifact (`rut-lsp.wasm missing or invalid`).

## Packages: two worlds, two truths

- **The RUN world** is embedded in `crates/rut-wasm` via `build.rs`
  `embed_zip` over `pkgs/{ink,http,flow,json}/rut`: provider-bearing
  source zips committed with their `web-wasm` artifacts. They mount by
  default. `RutEngine::mount_package(zipBytes)` mounts additional
  provider-bearing zips (idle-only; exact `(name, Spec)` is idempotent;
  same name with a different Spec coexists and resolves as an ambiguity
  error at compile).
- **The LSP dep lane** fetches the five pinned package source zips from
  jsDelivr (`src/lsp/std-pins.ts`, LSP-analysis-only) into the virtual
  `$RUT_HOME` store (`src/lsp/store-env.ts`). Completion, hover, and the
  check lane light up when the walk lands; the deps panel shows per-dep
  status. These LSP pins never drive `RutEngine`.

The run lane's capability grants default to catalog v1 browser
capabilities (`browser:console`, `browser:fetch`); `set_capabilities`
replaces them idle-only, invalidates the compiled program (next compile
validates under the new grants), and reports refusals through
`CompileResult.error`.

## Auto-run and the editor

- **Selecting a case runs it immediately** — the panes populate the
  moment a case opens. Auto-runs use a 10k checkpoint-unit watchdog
  (fuel checkpoints are compiler/runtime `FuelTick` units, not old op
  counts).
- **Edits auto-run once typing settles** — the 120 ms debounce lane,
  LAST-WINS.
- **Pending work is driven asynchronously**: a run returns `pending`
  plus an absolute `nextDeadline` (Date.now epoch ms) for timers, or
  uses the `set_wake` callback for async host work; the runner schedules
  a later `resume()` (never synchronous reentry). A fresh case/compile
  calls `abandon()` first.
- **Fuel is opt-in**: the default is uncapped; enabling the fuel box
  arms a checkpoint budget. Exhaustion is a terminal `OutOfFuel` trap
  and a fresh run retries with a new budget (no resumable frame).
- **Editing**: Tab isn't captured (Shift+Tab walks focus out), Escape
  blurs, long sources scroll inside the editor, the overlay stays
  aligned via the LSP tokens call.

## Run it yourself / acceptance gates

- `npm run smoke` drives the shipped `public/rut.wasm` and
  `public/rut-lsp.wasm` headlessly in Node: envelope key sets, every
  case compile/run, line capture, pending timer/resume, abandon,
  capability denial, fuel trap/fresh run, provider-bearing
  `mount_package` fixture, the grep gate, the LSP highlight/census, and
  the LSP-only dep lane.
- `npm run e2e` (or `node scripts/e2e-browser.mjs` from `demo/`) is the
  self-serving browser gate: builds wasm + the page bundle, serves
  `dist/` on a random local port, drives the test-only `e2e.html` page
  with `agent-browser`, and stops the server. It covers compile → run →
  line capture → pending/resume timer → provider mount/failure →
  capability denial → abandon → fuel trap/new run through
  `window.__rutE2E` (not part of the normal App UI).
- For manual drives: `npm run build`, serve `dist/` with any static
  server, open `/` (the playground) or `/e2e.html` (the test harness).

## The wasm contract

`src/wasm/rut-api.d.ts` is the source of truth:

```ts
class RutEngine {
  compile(src: string): string;                    // CompileResult JSON
  compile_manifest(src: string, manifest: string): string;
  mount_package(zip: Uint8Array): string;          // {ok,package,spec,error}
  set_capabilities(grantsJson: string): string;    // {ok,error}; idle-only
  set_wake(callback: (() => void) | null): void;
  run(fuel: bigint, heapBytes: bigint): string;    // RunResult JSON; 0n = uncapped
  resume(): string;                                // drive pending work; no fuel arg
  abandon(): string;                               // {ok,trap}
}
```

`CompileResult { diags, ast, dump, runnable, error }`; `RunResult {
lines, trap, err, fuelUsed, heapBytes, pending, nextDeadline }` where
`fuelUsed`/`heapBytes`/`nextDeadline` are decimal strings, `lines` are
cumulative run+resume, and `err` is the distinct returned `(?T, err)`
channel. No `irDump`, `output`, numeric fuel fields, `parked`,
`dropFrame`, or `resume(extraFuel)` exist.

Default budgets: 10k auto-run checkpoint watchdog / uncapped ▶ Run;
4 MiB heap. Case `fuel-demo` intentionally loops forever to demonstrate
the terminal `OutOfFuel` trap + fresh run; `timer-pending` demonstrates
the pending timer resume lane.

## Layout

```
src/
  main.tsx               createRoot bootstrap
  App.tsx                layout, run/pending wiring, budget state, boot-error panels
  cases.ts               prepared cases (name, blurb, source)
  examples/              the classics — real .rut files
  runner.ts              wasm-or-error resolution, wake/timer pending pump
  e2e/harness.ts         test-only window.__rutE2E harness (for e2e.html)
  lsp/                   the rut-lsp.wasm binding, dep store env, pins, overlay
  wasm/rut-api.d.ts      the pinned compile/run/envelope contract
  smoke/smoke-entry.ts   the smoke bundle's exports
  components/
    CaseList.tsx         case selector
    DepsPanel.tsx        LSP dep lane status/add interface
    Editor.tsx           textarea over highlighted overlay
    Panes.tsx            Output / AST / Wasm tabs + compile diags
    StatusBar.tsx        run, budget inputs, fuel/heap/pending/trap strings
scripts/
  preflight-wasm.mjs     dev/build artifact preflight
  copy-wasm.mjs          build:wasm's curated copy step
  smoke.mjs              headless node gate over the shipped artifacts
  e2e-browser.mjs        self-serving agent-browser gate + local server
e2e.html                 test-only harness page (not linked from the app)
rspack.config.ts         page bundle + e2e harness entries
rspack.smoke.config.ts   bundles the app surface for node (dist-smoke/, gitignored)
```

## Mobile

The page is responsive below 880px — pure CSS over the same markup: the
three columns stack into a horizontal case-chip strip, a height-bounded
editor row (the textarea stays the scroller), and the panes; the status
bar wraps. Touch targets get `pointer: coarse` sizing and the shell
rides `100dvh`.

## Honest limits

- **No expected-output machinery.** Every run executes for real and the
  Output pane shows exactly what it produced.
- **The wasm host mounts fixed packages, not every package**: `ink`,
  `http`, `flow`, `json` are embedded provider-bearing zips; extra
  packages mount through `mount_package` with provider artifacts. The
  core prelude rides free of host rows; `map<K, V>` is the primitive
  keyed collection.
- **dist/ ships production React**; `npm run dev` keeps react-refresh.
- **The highlight is one async `analyze` call per debounce** (120 ms,
  full-sync, whole doc); no delta endpoint upstream.
- **Classifier gaps are recorded, not worked around.**
