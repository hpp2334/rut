# rut demo page

The wasm playground for the rut language — see
[the book](../docs/src/README.md): pick a prepared
case or edit your own, run it, and inspect **Output / AST / IR** — every
run under an explicit fuel + heap budget
([resource limits](../docs/src/reference/resource-limits.md)).

## Quickstart

```
cd demo
npm install
npm run build:wasm  # builds BOTH artifacts (rut.wasm + rut-lsp.wasm) and copies them to public/
npm run dev         # http://localhost:8080 (dev server; react-refresh lives only here)
npm run dev:channel # dev server + a throwaway https://<random>.trycloudflare.com URL for the room
                    # (Cloudflare QUICK tunnel: no account, no config; needs `cloudflared` on PATH)
npm run build       # -> dist/ (static; ships both wasm artifacts alongside the bundle)
npm run smoke       # headless gate: every case really runs, no browser
```

`dev`/`build` preflight the artifacts (loud, name the exact build
command); `build:wasm` copies them with the same curated loud-fail.

> The static `dist/` build carries no react-refresh machinery — its
> runtime exists only under `rspack serve`. Shipping it in `dist/` used
> to kill the page on load (`ReferenceError: $RefreshReg$ is not
> defined`, an empty `#root`); the phase-4 browser drive caught it and
> the refresh plugin now rides the `dev` lane only (`rspack.config.ts`).
> Serving `dist/` needs any static file server — see "Drive it
> yourself".

## Modes

- **wasm mode (live)**: the page probes `GET /rut.wasm` at boot —
  `npm run build:wasm` drops the artifact at `public/rut.wasm`, and the
  page runs real `compile`/`run` calls through the wasm-bindgen
  `RutEngine` of the `rut-wasm` crate (see `src/wasm/rut-api.d.ts` and
  `../crates/rut-wasm/src/lib.rs`). Every run really executes; the
  Output pane is the result surface. The banner
  names the real engine slice mounted into the wasm host.
- **error mode**: there is no preview fallback. A missing/invalid
  artifact boots a full-page panel naming the exact
  `npm run build:wasm` command; the panes never mount. The same law
  covers the highlight artifact: a missing/invalid `rut-lsp.wasm` is
  the page state too (`rut-lsp.wasm missing or invalid`) — highlight
  rides the analyzer or the page says so, never a monochrome shrug
  dressed up as success.

## Deps (the playground is a real dep consumer)

The packages ride the DEP lane here, nothing ambient beyond `core`: the page
boots without them, then fetches the six package source zips from jsDelivr's
gh lane at a **pinned commit sha** (the urls + sha256 pins baked in
`src/lsp/std-pins.ts`, mirroring `crates/rut-cli/template/rut.lock` —
the sha ref serves before the tag exists and is stricter after),
verifies each zip's hash, and installs it into an in-memory
`$RUT_HOME` (`src/lsp/store-env.ts` — the exact shape `rut install`
lays: `deps/<name>@<sha256[:16]>/meta.json` + `unpack/`). The
analyzer's read-only dep walk mounts that world, so **completion,
hover, and the check lane light up when the walk lands** — the deps
panel shows the per-dep status.

- **Custom deps**: paste any source-zip url (e.g. the myhost fixture
  shape) — the page fetches, hashes, installs, and declares it
  (manifest + lock rows), then re-walks. The dep completes and
  type-checks through the editor lanes.
- **The RUN lane is a different world**: ▶ Run (and auto-run) compile
  against the wasm engine's own mounted slice, which carries the package
  heads but not your custom deps — a run of a custom-dep program
  refuses honestly in the output pane while the editor stays clean.
  Two lanes, two truths, both named.

## Auto-run and the editor (the journey batch's visible changes)

Runs happen without the button:

- **Selecting a case runs it immediately** — the panes populate the
  moment a case opens. Auto-runs use a fixed 1M-fuel auto budget.
- **Edits auto-run once typing settles** — the same 120 ms debounce
  lane as the highlight, LAST-WINS: a rapid burst lands exactly one
  run.
- **Any auto-run drops a parked frame** — Resume can never point at a
  frame from a foreign source. The park→resume lesson stays an
  explicit ▶ Run sequence; the fuel-demo case parks the moment you
  select it.
- **▶ Run itself is unchanged**: it runs at the fuel box's budget
  (default 10M).

The editor:

- **Long sources scroll inside the editor** — the textarea is the
  scroller (height-bounded) and the gutter + overlay follow its scroll;
  the page around the editor never scrolls away.
- **Selection is legible** — the band is the accent at 25% alpha, so
  the highlighted glyphs (and any squiggle underneath) show through it.
- **The keyboard model** — unmodified Tab inserts two spaces and keeps
  focus; Shift+Tab walks focus back out of the editor; Escape blurs it.
  Run, Resume, the budget inputs, and the pane tabs are reachable by
  keyboard.

## Drive it yourself (the no-fake acceptance)

The smoke proves the engine slice headlessly; the browser proves the
page. Phase 4's recorded drive (headless Chrome, static server):

```
cd demo && npm run build
(cd dist && python3 -m http::server 8123)   # any static server works
# open http://127.0.0.1:8123/
```

What was verified, state by state:

1. **boot** — banner reads `live — rut.wasm · …`, all 26 cases listed,
   the overlay already painting LSP tokens;
2. **run-verified** — Run on `hello, format`: real output
   (`hi rut! n=42 tab:` / `sour`), fuel 39 / heap 261 B, chip
   `✓ matches expected @ 10M fuel`;
3. **squiggle** — `let n = 41 + 1;` → `41 + ;`: the offending `;`
   renders a wavy underline titled
   `expected an expression, found \`;\``; the chip retires on edit
   (the verdict belongs to the last run — the journey batch's auto-run
   then re-verdicts it once typing settles);
4. **maps-case** — the gap-filler `maps & sets`: a real run through
   the primitive `map<K, V>` lane (a set is `map<K, nil>`), verified
   green.

The demo-journey batch later re-drove this whole journey end-to-end
(before/after pairs for every fix).

## The wasm contract

`src/wasm/rut-api.d.ts` is the source of truth:

```ts
compile(src): { diags, ast, irDump, binary? }
run(binary, { fuel, heapBytes }): { output, trap?, fuelUsed, heapBytes, parked? }
resume(extraFuel): { ... }        // continues the PARKED frame — real
                                  // park/resume (`resume` on the engine),
                                  // output accumulates, never a re-run
dropFrame(): number               // retire a parked frame (case switch,
                                  // any auto-run)
```

The demo host exposes the logger to the guest — float math is the
engine's own, no host rows.
Default budgets: 10M fuel / 4 MiB heap. Case 8 intentionally loops
forever to demonstrate `Trap::OutOfFuel` + the resume button — at the
default budget zero ticks fit in 10M; a raised fuel box or a Resume
lets the SAME frame run on and the ticks start appearing.

## Layout

React + rspack + TypeScript — no editor dependency; the
classic double-layer textarea (CodeMirror is a noted upgrade path):

```
src/
  main.tsx               createRoot bootstrap
  App.tsx                layout, run/resume wiring, budget state, boot-error
                         panels (runner + LSP), the debounced re-analyze
  cases.ts               prepared cases (name, blurb, source)
  examples/              the classics — real .rut files
    index.ts             metadata + raw .rut imports (asset/source);
                         playground order
  runner.ts              wasm-or-error resolution (no fallback)
  lsp/
    rut-lsp.ts           the standalone rut-lsp.wasm binding:
                         the wasm-bindgen RutLsp struct, ONE analyze call per change
    store-env.ts         the virtual $RUT_HOME + workspace (MemoryEnv), the zip
                         install lane (meta.json + unpack/ — rut install's shape)
    std-pins.ts          the six package rows: sha-pinned CDN urls + the lock's sha256s
    overlay.ts           tokens+diags -> overlay spans (pure, smoke-driven)
  wasm/rut-api.d.ts      the compile/run/resume contract
  smoke/smoke-entry.ts   the smoke bundle's exports (the app's own surface)
  components/
    CaseList.tsx         case selector (groups: cases, classics)
    DepsPanel.tsx        the dep lane's face: per-dep status, the custom-dep add
                         (url → fetch → install → declare → re-walk), the walk's hints
    Editor.tsx           transparent textarea OVER a highlighted <pre> overlay
                         (same metrics, scroll-synced; squiggles + hover tip; the
                         completion popup — trigger chars + Ctrl+Space)
    Panes.tsx            Output / AST / IR tabs + compile diags
    StatusBar.tsx        run/resume, fuel+heap inputs, telemetry
scripts/
  preflight-wasm.mjs     dev/build artifact preflight (loud, both artifacts)
  copy-wasm.mjs          build:wasm's curated copy step (loud)
  smoke.mjs              THE SMOKE: headless gate over the shipped artifacts
rspack.config.ts         the page bundle (refresh = dev lane only — see the
                         callout above)
rspack.smoke.config.ts   bundles the app surface for node (dist-smoke/, gitignored)
```

## Mobile

The page is responsive below 880px — pure CSS over the same markup, no
component changes: the three columns stack into a horizontal case-chip
strip, a height-bounded editor row (the textarea stays the scroller —
the H-2 law holds), and the panes; the status bar wraps. Touch targets
get `pointer: coarse` sizing, hover-only styles hide behind
`(hover: hover)`, and the shell rides `100dvh` so browser chrome never
covers the status bar. `index.html` ships `maximum-scale=1` to stop
iOS Safari's focus auto-zoom on the 12px code editor — iOS keeps pinch
zoom regardless; Android forgoes it (honest trade, not a silent one).

## Honest limits

- **No expected-output machinery.** Every run — a prepared case or a
  free-form edit — executes for real, and the Output pane shows exactly
  what it produced; there is nothing to match against.
- **The wasm host mounts a slice, not every package**: ink, flow,
  futures, strbuild, json, http — the host rows live inside their own
  pkgs (the logger, the launchers, the builder, the net/stream lanes) —
  the core prelude
  rides free of rows, and keyed collections are the VM's primitive
  `map<K, V>` (no package). `await`
  runs against the mounted `futures` rows; bare `select` is an
  ordinary identifier — the racers are
  `futures`' `select2`/`select_all`.
- **dist/ ships production React** (the build lane's mode split —
  `npm run dev` keeps react-refresh + dev React for iteration). The
  development-mode validators that used to burn ~27% of active CPU on
  big-doc keystrokes are gone from the shipped bundle; switching the
  mode was its own measured pass, not a silent change.
- **The highlight is one `analyze` call per keystroke-debounce** (120
  ms, full-sync, whole doc). Doc-sized sources make that milliseconds
  (measured 9.3 ms at 1560 lines); there is no delta endpoint upstream,
  and the measured numbers keep it a menu item, not a silent change.
- **Classifier gaps are recorded, not worked around.**
