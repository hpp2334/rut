// THE SMOKE (the phase 1 gate, extended in phase 2) — headless, no
// browser, demo-owned.
//
// Drives the SAME RutApi the React app uses (the bundled
// src/runner.ts + src/cases.ts + src/examples —
// dist-smoke/rut-api.cjs) against the SHIPPED public/rut.wasm:
//   1. the runner law: a missing/invalid artifact boots to mode
//      "error" naming the exact `npm run build:wasm` command; the
//      error runner has no working methods — no silent anything;
//   2. every prepared case (10 inline + 18 classics) REALLY compiles
//      and runs through the wasm engine at the shipped default budget
//      (fuel off — uncapped; fuel-demo's infinite-loop source is
//      covered by the resume lane's explicit budgets); the only trap
//      admitted here is the one case whose LESSON is a trap (its
//      blurb says so), plus the uncapped-proof lane: >10M ops of
//      bounded work completes at fuel 0 with fuelUsed still counted;
//   3. the resume is REAL (survey D5): the parked frame continues —
//      zero-budget resume re-traps at the parked pc, +16M resume
//      carries tick 2000000 (a re-run would print tick 1000000
//      again), fuelUsed is cumulative across legs;
//   4. a non-rut source gets real diagnostics and no program — the
//      preview-era fake clean compile is dead;
//   5. THE GREP GATE (phase 2, survey §2): no dead-surface shapes
//      anywhere under demo/src — dataclass-as-keyword, `where`
//      clauses, `Ptr<`, `Hashable`, the removed `mapset` pkg, postfix
//      `?T`, the repealed `pub(mod)`/`pub(self)` scoping, the dead
//      `&&=`/`||=` tokens, and the inline `mod NAME {` block (scoped
//      to .rut sources) — scanned over the WHOLE tree, comments
//      included, whitelist nothing (the todolist app-law precedent);
//   6. THE HIGHLIGHT (phase 3, survey D3): through the SAME demo
//      binding the editor uses (src/lsp/rut-lsp.ts bundled into the
//      smoke entry) over the SHIPPED public/rut-lsp.wasm — the 14-type
//      legend, ZERO false diagnostics across all 28 cases (the
//      extension e2e's own law applied to the demo), and a census of
//      known lines across the cases (keywords, primitives, types, fn
//      names, strings at known positions) whose token classes match
//      ground truth through the shared decodeTokens, and the overlay
//      builder (the exact paint path) reconstructing every source
//      EXACTLY — the double-layer alignment law. 6b: the signature
//      bubble's query — the verbatim label + the active slot through
//      the same binding.
//   7. THE DEP LANE (phase 5): the browser boot offline — flow packed
//      live from `pkgs/flow/rut` and myhost from the relocated test fixture,
//      installed into the demo's own MemoryEnv (the virtual $RUT_HOME)
//      exactly the way the page boots, the walk mounting them through
//      the shipped binding; brace completion + the custom-dep lane +
//      the check lane over the project doc, and the honest refusal for
//      a declared-but-absent row.
//
// Exit 0 = every case really ran. Any failure exits 1 LOUD.
'use strict';

import { createRequire } from 'node:module';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { join, dirname } from 'node:path';

const require = createRequire(import.meta.url);
const here = dirname(fileURLToPath(import.meta.url));

const DEMO = join(here, '..');
const BUNDLE = join(DEMO, 'dist-smoke', 'rut-api.cjs');
const ARTIFACT = join(DEMO, 'public', 'rut.wasm');
const COMMAND = 'npm run build:wasm';

let failures = 0;
let passes = 0;

function check(cond, label, detail) {
  if (cond) {
    passes += 1;
    console.log(`  ok  ${label}`);
  } else {
    failures += 1;
    console.error(`FAIL  ${label}${detail ? `\n      ${detail}` : ''}`);
  }
}

function linesEqual(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

/** Node Buffers pool their ArrayBuffer — hand boot an EXACT copy */
function exactAB(buf) {
  return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
}

const api = require(BUNDLE);

// ---- 1. the runner law ----

console.log('\n[1] the runner law: missing/invalid artifact => mode "error"');

{
  const missing = await api.Runner.boot(async () => {
    const e = new Error('not found');
    throw e;
  });
  check(missing.state.mode === 'error', 'missing artifact boots to error mode', missing.state.mode);
  check(
    missing.state.banner.includes(COMMAND),
    'the error names the exact build command',
    missing.state.banner,
  );
  check(!missing.isLive, 'the error runner is not live');
  let threw = false;
  try {
    missing.compile('offer function main() {}');
  } catch {
    threw = true;
  }
  check(threw, 'an error runner refuses compile — no silent fallback');
  threw = false;
  try {
    missing.run(api.DEFAULT_BUDGET);
  } catch {
    threw = true;
  }
  check(threw, 'an error runner refuses run — no silent fallback');
}

{
  const garbage = await api.Runner.boot(async () => new Uint8Array([0, 1, 2, 3]));
  check(garbage.state.mode === 'error', 'a non-wasm artifact boots to error mode');
  check(garbage.state.banner.includes(COMMAND), 'the invalid-artifact error names the command');
}

{
  // an artifact truncated mid-magic cannot instantiate — boot must turn
  // the throw into the error panel, never a half-working page
  const stub = await api.Runner.boot(async () =>
    exactAB(readFileSync(ARTIFACT).subarray(0, 64)),
  );
  check(stub.state.mode === 'error', 'a truncated artifact boots to error mode');
  check(stub.state.banner.includes(COMMAND), 'the truncated-artifact error names the command');
}

// ---- 2. the real artifact: every case REALLY compiles and runs ----

console.log('\n[2] every prepared case: REAL compile + run at the shipped default (uncapped)');

const bytes = exactAB(readFileSync(ARTIFACT));
const runner = await api.Runner.boot(async () => bytes);
check(runner.state.mode === 'wasm', 'the artifact boots to wasm mode', runner.state.banner);
check(runner.isLive, 'the wasm runner is live');

const all = [...api.CASES, ...api.EXAMPLES];
check(all.length === 28, 'the full corpus is present (10 inline + 18 classics)', String(all.length));

// the trap the corpus teaches BY DESIGN (the case's blurb says so) —
// the only trap admitted in the uncapped default lane. fuel-demo is
// not here: its source is an infinite loop and the shipped default is
// uncapped, so its compile+run is pinned by the resume lane's
// explicit budgets below.
const TAUGHT_TRAPS = {
  'stack-trace': 'IndexOutOfBounds',
};

for (const c of all) {
  runner.dropFrame();
  const compiled = runner.compile(c.source);
  check(
    compiled.diags.length === 0,
    `${c.id}: compiles clean`,
    JSON.stringify(compiled.diags?.map((d) => d.msg)),
  );
  check(Boolean(compiled.runnable), `${c.id}: program emitted`);
  check(
    Boolean(compiled.ast),
    `${c.id}: structured AST present`,
  );
  check(
    typeof compiled.irDump === 'string' &&
      compiled.irDump.length > 0 &&
      !compiled.irDump.includes('requires the wasm build'),
    `${c.id}: real IR dump (no placeholder)`,
  );
  // fuel-demo's source is an infinite loop: uncapped (the shipped
  // default) it would hang this gate — the resume lane below covers
  // its compile+run at explicit budgets
  if (c.id === 'fuel-demo') continue;
  // THE FAILED-COMPILE GUARD (phase 1, task B): a failed compile has
  // NO program — one stale case used to kill every check after it.
  // The compile checks above already recorded the failure LOUD (the
  // diags + the program-emitted check); the run is skipped, the
  // verdict stays red, and the gate completes with the full census
  // instead of dying.
  if (!compiled.runnable) continue;
  const res = runner.run(api.DEFAULT_BUDGET);
  const taught = TAUGHT_TRAPS[c.id];
  if (taught) {
    check(
      res.trap === taught,
      `${c.id}: REAL run ends on its teaching trap (${taught})`,
      JSON.stringify({ trap: res.trap, output: res.output }),
    );
  } else {
    check(
      res.trap === undefined,
      `${c.id}: REAL run completes without trap`,
      JSON.stringify({ trap: res.trap, output: res.output }),
    );
  }
}

// ---- 2b. the uncapped default is REALLY uncapped ----

console.log('\n[2b] fuel off by default: >10M ops of bounded work, no cap');

{
  // ~10 ops/iteration (the fuel-demo shape), bounded: ~20M ops — more
  // than any hidden default cap. At fuel 0 (the ABI's uncapped
  // encoding) this MUST complete: no OutOfFuel, the expected output
  // line, and fuelUsed still counted (the engine counts fuel_used
  // unconditionally — observability survives the missing cap).
  const src = [
    'import { Logger } from \"ink\";',
    '',
    'offer function main() {',
    '    let log = Logger::new("case");',
    '    let i = 0;',
    '    while (i < 2000000) {',
    '        i += 1;',
    '    }',
    '    log.info(f"done {i}");',
    '}',
  ].join('\n');
  runner.dropFrame();
  const compiled = runner.compile(src);
  check(
    compiled.diags.length === 0,
    'the burn source compiles clean',
    JSON.stringify(compiled.diags?.map((d) => d.msg)),
  );
  const res = runner.run({ fuel: 0, heapBytes: api.DEFAULT_BUDGET.heapBytes });
  check(
    res.trap === undefined,
    'fuel 0 does NOT cap the run (no OutOfFuel)',
    JSON.stringify({ trap: res.trap, output: res.output }),
  );
  check(
    linesEqual(res.output, ['done 2000000']),
    'the uncapped run output is exact',
    JSON.stringify(res.output),
  );
  check(
    res.fuelUsed > 10_000_000,
    `fuelUsed still counts when uncapped (${res.fuelUsed})`,
  );
}

// ---- 3. the resume is REAL — and it IS the explicit-enable story ----

console.log('\n[3] the resume: the parked frame CONTINUES — never a re-run');

// every budget in this lane is EXPLICIT (12M / resume(0) / +16M):
// with fuel off by default, this is the opt-in path — park on
// OutOfFuel, re-fuel the SAME frame, continue
const fuel = api.CASES.find((c) => c.id === 'fuel-demo');
runner.dropFrame();
{
  // the compile LOADS the program — the engine carries it and the run
  // below boots it (no bytes ride between the two calls)
  runner.compile(fuel.source);
  // leg 1 at 12M: one tick (~10M ops to reach i=1M), then parked
  const leg1 = runner.run({ fuel: 12_000_000, heapBytes: api.DEFAULT_BUDGET.heapBytes });
  check(leg1.parked === true, 'the frame parks on OutOfFuel (parked:true in the envelope)');
  check(
    linesEqual(leg1.output, ['tick 1000000']),
    'leg 1 output is the one tick',
    JSON.stringify(leg1.output),
  );
  check(leg1.trap === 'OutOfFuel', 'leg 1 traps OutOfFuel');

  // zero-budget resume: re-traps at the parked pc — same output, same
  // spent counter. A restart cannot burn 12M ops on a 0 budget.
  const zero = runner.resume(0);
  check(zero.parked === true, 'resume(0) parks again at the same pc');
  check(
    linesEqual(zero.output, ['tick 1000000']),
    'resume(0) prints nothing new — the frame is where it was parked',
    JSON.stringify(zero.output),
  );
  check(
    zero.fuelUsed >= leg1.fuelUsed && zero.fuelUsed < leg1.fuelUsed + 1_000,
    `resume(0) keeps the cumulative counter (${zero.fuelUsed} vs ${leg1.fuelUsed})`,
  );

  // +16M: the frame CONTINUES — i is still ~1.2M, so the next tick is
  // tick 2000000; a re-run from scratch would print tick 1000000 again
  const leg2 = runner.resume(16_000_000);
  check(
    linesEqual(leg2.output, ['tick 1000000', 'tick 2000000']),
    'resume(+16M) CONTINUES: tick 2000000 — no restarted tick 1000000',
    JSON.stringify(leg2.output),
  );
  check(!leg2.output.some((l) => l === 'tick 3000000'), '16M more ops cannot reach tick 3000000');
  check(leg2.trap === 'OutOfFuel' && leg2.parked === true, 'the loop parks again (it is infinite)');
  check(
    leg2.fuelUsed > 26_000_000,
    `fuelUsed is cumulative across legs (${leg2.fuelUsed}) — a fresh 16M run can never report that`,
  );

  // drop retires the frame; a further resume is LOUD
  runner.dropFrame();
  const after = runner.resume(1_000_000);
  check(
    typeof after.trap === 'string' && after.trap.includes('no parked frame'),
    'resume with no frame is loud',
    String(after.trap),
  );
  check(after.parked === false, 'the loud resume parks nothing');
}

// ---- 4. compile diags are real ----

console.log('\n[4] a non-rut source gets real diagnostics — no fake clean compile');

{
  const bad = runner.compile('this is not rut at all');
  check(bad.diags.length > 0, 'diagnostics are real', JSON.stringify(bad.diags?.map((d) => d.msg)));
  check(bad.runnable === false, 'no program for a source that does not parse');
}

// ---- 5. the dead-surface grep gate (phase 2, survey §2) ----

console.log('\n[5] the grep gate: no dead-surface shapes anywhere under demo/src');

{
  // the audit's removals, as exact shapes. The scan covers EVERY file
  // under demo/src — comments included, whitelist nothing: a comment
  // that teaches a dead spelling is the same dishonesty as code that
  // uses it. `mapset` is word-bounded so unrelated identifiers do not
  // trip it; the postfix-`?` shape matches only
  // type position (`i32?`, `Node?)` — word char/`]`, then `?`, then a
  // type follower — so prefix `?T`, optional chaining, and ternaries
  // never trip it. A row may carry a third element — a rel-path filter —
  // scoping it where prose could collide (the inline `mod` block:
  // .rut sources only).
  const DEAD_SHAPES = [
    ['dataclass (the dead record keyword — records are spelled `struct`)', /\bdataclass/],
    [
      '`struct` declaration (not a keyword — the record form is `struct`)',
      /\bclass\s+[A-Za-z_]\w*\s*\{/,
      /\.rut$/,
    ],
    ['`where` clause (removed — inline `requires`)', /\bwhere\b/],
    ['`Ptr<` (the removed pointer type — the shape is the nullable `?T`)', /Ptr</],
    ['`Hashable` (the removed key contract — keys are admitted by the union bound)', /\bHashable\b/],
    ['`mapset` (the removed pkg — the lane is the primitive map)', /\bmapset\b/],
    ['postfix `?T` (the nullable is prefix-only)', /[A-Za-z0-9_\]]\?(?=[;,=>)]|\s*$)/],
    ['`pub(mod ..)` (the grammar refuses — pub(..) spells `super` or `pkg`)', /\bpub\(mod\b/],
    ['`pub(self ..)` (the grammar refuses — the unannotated default is private)', /\bpub\(self\b/],
    ['`&&=` (the dead token — the compound-assign family never spelled it)', /&&=/],
    ['`||=` (the dead token — the compound-assign family never spelled it)', /\|\|=/],
    [
      'inline `mod NAME {` block (repealed — one mod grammar: the decl is `mod name;`)',
      /\bmod\s+[A-Za-z]\w*\s*\{/,
      /\.rut$/,
    ],
    // the file-is-the-module retirements (phase 2): the `use` head, the
    // `mod` decl, and the retired record are dead spellings — the edge
    // is `import { .. } from "<spec>"`, a file joins when an import
    // names it, and the root record is `index.rut`. (The record's row
    // spells its pattern in pieces so this file itself never carries
    // the dead spelling — the retirement gate greps the whole tree.)
    ['`use H::` (the retired import head — the edge is `import { .. } from "H"`)', /\buse\s+[a-z_]\w*::/],
    [
      '`mod NAME;` declaration (retired — a file joins the package when an import names it)',
      /^\s*(pub(\(pkg\))? )?mod [a-z_]+;/,
      /\.rut$/,
    ],
    [
      ['`mod', '.rut` (the retired record — the root is `index.rut`)'].join(''),
      new RegExp('mod[.]rut'),
    ],
  ];

  function walk(dir) {
    const out = [];
    for (const entry of readdirSync(dir)) {
      const p = join(dir, entry);
      if (statSync(p).isDirectory()) {
        out.push(...walk(p));
      } else {
        out.push(p);
      }
    }
    return out;
  }

  const files = walk(join(DEMO, 'src')).sort();
  // a coverage floor, not a count pin: the tree moves as files come
  // and go — the law is that the scan covers ALL of it
  check(files.length >= 30, `the scan covered ${files.length} files under demo/src`, String(files.length));

  let hits = 0;
  for (const file of files) {
    const text = readFileSync(file, 'utf8');
    const rel = file.slice(DEMO.length + 1);
    for (const [label, re, only] of DEAD_SHAPES) {
      if (only && !only.test(rel)) continue;
      const lines = text.split('\n');
      for (let i = 0; i < lines.length; i++) {
        if (re.test(lines[i])) {
          hits += 1;
          console.error(`FAIL  ${rel}:${i + 1}: ${label}\n      ${lines[i].trim()}`);
        }
      }
    }
  }
  check(hits === 0, 'no dead-surface shapes in demo/src', `${hits} hits`);
}

// ---- 6. the highlight: LSP semantic tokens through the demo binding ----

console.log('\n[6] the highlight: semantic tokens + diagnostics through the demo binding');

const LSP_ARTIFACT = join(DEMO, 'public', 'rut-lsp.wasm');
if (!existsSync(LSP_ARTIFACT)) {
  console.error(
    `smoke: public/rut-lsp.wasm not found — this gate drives the SHIPPED ` +
      `artifact through the demo's own binding; build it first:\n` +
      `  cd demo && npm run build:wasm  (builds both artifacts)`);
  process.exit(1);
}

{
  // the SAME RutLsp class the React app boots — the exact load path,
  // minus the browser host (the extension's e2e pattern)
  const lsp = await api.RutLsp.boot(async () => exactAB(readFileSync(LSP_ARTIFACT)));

  // the legend: the demo's CSS map keys on these NAMES (index -> name
  // -> tok-<name>), never on a hardcoded order — an async bridge now
  const legend = await lsp.legend;
  check(
    legend.length === 15,
    'the legend carries the ABI-reported 15 token types',
    JSON.stringify(legend),
  );
  for (const want of ['keyword', 'number', 'string', 'type', 'function', 'method', 'enumMember', 'namespace']) {
    check(legend.includes(want), `the legend names '${want}'`);
  }

  // ZERO false diagnostics across all 28 cases through the binding —
  // the extension e2e's own law (a gate that cannot pass while the
  // shipped artifact and the language drift), applied to the demo
  const analyses = new Map();
  for (const c of all) {
    const a = await lsp.analyze(`file:///smoke/${c.id}.rut`, c.source);
    analyses.set(c.id, a);
    check(
      a.diags.length === 0,
      `${c.id}: zero false diagnostics through the binding`,
      JSON.stringify(a.diags.map((d) => d.message)),
    );
    check(
      a.tokens.data.length > 0,
      `${c.id}: non-empty semantic token stream`,
    );
  }

  // THE CENSUS: known lines across the cases — keywords, primitives,
  // types, fn names, strings at known positions — the token classes
  // match ground truth (every entry pinned against the shipped
  // artifact's observed classification of that exact position)
  const CENSUS = [
    // keywords
    ['hello-format', /^function describe\(/, 'function', 'keyword'],
    ['hello-format', /^enum Flavor \{/, 'enum', 'keyword'],
    ['hello-format', /return when \(f\) \{/, 'when', 'keyword'],
    ['values-and-pointers', /^struct Point \{/, 'struct', 'keyword'],
    ['values-and-pointers', /const p = Point \{/, 'const', 'keyword'],
    ['sieve', /^import \{ Logger \} from "ink";/, 'import', 'keyword'],
    ['sieve', /^offer function main\(\) \{/, 'offer', 'keyword'],
    // the import edge: the specifier is a string literal now, the
    // imported name rides the capitalization law (capitalized = type)
    ['sieve', /^import \{ Logger \} from "ink";/, '"ink"', 'string'],
    ['sieve', /^import \{ Logger \} from "ink";/, 'Logger', 'type'],
    ['fuel-demo', /while \(true\) \{/, 'while', 'keyword'],
    ['fuel-demo', /while \(true\) \{/, 'true', 'keyword'],
    ['ex-type-aliases', /^interface Labeled \{/, 'interface', 'keyword'],
    ['ex-type-aliases', /function label\(self\) -> str;/, 'self', 'keyword'],
    ['ex-structs', /^struct Rect \{/, 'struct', 'keyword'],
    // primitives (contextual type names — the `type` class in type position)
    ['hello-format', /^function describe\(/, 'str', 'type'],
    ['values-and-pointers', /^struct Point \{/, 'f32', 'type'],
    ['sieve', /^function sieve\(limit: i32\) -> \[i32\] \{/, 'i32', 'type'],
    ['tuple-errors', /^function parse_u8\(s: str\) -> \(i32, str\) \{/, 'str', 'type'],
    ['ex-type-aliases', /^type Meters = i64;/, 'i64', 'type'],
    // types
    ['opaque', /opaque::downcast<Point>\(box1\);/, 'Point', 'type'],
    ['sieve', /^function sieve\(limit: i32\) -> \[i32\] \{/, 'i32', 'type'],
    ['ex-type-aliases', /^type Meters = i64;/, 'Meters', 'type'],
    ['ex-closures-generics', /function sum\(xs: \[i32\]\) -> i32 \{/, 'i32', 'type'],
    // function names
    ['hello-format', /^function describe\(/, 'describe', 'function'],
    ['sieve', /^function sieve\(limit: i32\) -> \[i32\] \{/, 'sieve', 'function'],
    ['tuple-errors', /^function parse_u8\(s: str\) -> \(i32, str\) \{/, 'parse_u8', 'function'],
    ['closures-generics', /^function map<T, U>\(v: \[T\], f: function\(T\) -> U\) -> \[U\] \{/, 'map', 'function'],
    ['ex-closures-generics', /function sum\(xs: \[i32\]\) -> i32 \{/, 'sum', 'function'],
    // the import edges: a braced import name rides the capitalization
    // law — `math` (lowercase) classifies `function`, exactly the tier
    // the old dotted-path row pinned for the path segment; `panic` is
    // the same lowercase-braced tier as before
    ['ex-records', /^import \{ math \} from "builtin";/, 'math', 'function'],
    ['ex-structs', /^import \{ panic \} from "builtin";/, 'panic', 'function'],
    // strings
    ['hello-format', /let name = "rut";/, '"rut"', 'string'],
    ['when-exhaustive', /"red\+red"/, '"red+red"', 'string'],
    // the name positions the legend also owns (the overlay paints them)
    ['hello-format', /^enum Flavor \{/, 'Flavor', 'enum'],
    ['values-and-pointers', /^struct Point \{/, 'Point', 'struct'],
    ['when-exhaustive', /Color::Red\s+-> "red\+red",/, 'Red', 'enumMember'],
    ['hello-format', /let name = "rut";/, 'name', 'variable'],
    ['ex-type-aliases', /^interface Labeled \{/, 'Labeled', 'interface'],
    ['ex-type-aliases', /function label\(self\) -> str;/, 'label', 'method'],
  ];

  // [line, character] (0-based) of the needle on the first line
  // matching lineRe — the e2e-wasm.js helper, inlined
  function posOnLine(src, lineRe, needle) {
    const ls = src.split('\n');
    for (let i = 0; i < ls.length; i++) {
      if (!lineRe.test(ls[i])) continue;
      const ch = ls[i].indexOf(needle);
      if (ch < 0) break;
      return [i, ch];
    }
    throw new Error(`${JSON.stringify(needle)} not found on a line matching ${lineRe}`);
  }

  // the token class covering (line, ch), through the SHARED decode
  // the editor's overlay builder uses
  function tokenClassAt(id, line, ch) {
    const a = analyses.get(id);
    for (const t of api.decodeTokens(a.tokens.data)) {
      if (t.line === line && ch >= t.start && ch < t.start + t.length) {
        return legend[t.type];
      }
    }
    return null;
  }

  for (const [id, re, needle, want] of CENSUS) {
    const c = all.find((x) => x.id === id);
    let at;
    try {
      at = posOnLine(c.source, re, needle);
    } catch (err) {
      check(false, `${id}: census position for ${needle}`, String(err.message));
      continue;
    }
    const got = tokenClassAt(id, at[0], at[1]);
    check(
      got === want,
      `${id}: '${needle}' classifies ${want}`,
      `got ${JSON.stringify(got)} at ${at[0]}:${at[1]}`,
    );
  }

  // THE OVERLAY (the paint path, survey D4): the same builder the
  // editor renders must reconstruct every source EXACTLY (the
  // double-layer alignment law — a mis-cut span is visible drift) and
  // carry the token class on the exact span text
  for (const c of all) {
    const a = analyses.get(c.id);
    const lines = api.buildOverlay(
      c.source,
      api.decodeTokens(a.tokens.data),
      legend,
      a.diags,
    );
    const rebuilt = lines
      .map((spans) => spans.map((sp) => sp.text).join(''))
      .join('\n');
    check(
      rebuilt === c.source,
      `${c.id}: overlay spans reconstruct the source EXACTLY`,
      JSON.stringify(rebuilt.slice(0, 80)),
    );
  }
  {
    const hf = analyses.get('hello-format');
    const lines = api.buildOverlay(
      all.find((x) => x.id === 'hello-format').source,
      api.decodeTokens(hf.tokens.data),
      legend,
      hf.diags,
    );
    const ln = lines.findIndex((spans) =>
      spans.some((sp) => sp.text.includes('"rut"')));
    const stringSpan = ln >= 0
      ? lines[ln].find((sp) => sp.text === '"rut"')
      : undefined;
    check(
      stringSpan !== undefined && stringSpan.type === 'string',
      `hello-format: the overlay paints "rut" as a string span`,
      JSON.stringify(lines[ln]),
    );
  }

  // [6b] THE SIGNATURE BUBBLE (the signature-help lane's headless
  // probe, beside the `complete` one): through the SAME binding, over
  // a case source with a known call — the answer carries the verbatim
  // label and the right activeParameter at each keystroke position.
  // when-exhaustive's `mix` is a local 2-param fn: `(` opens on slot
  // 0, the `,` advances to slot 1, the in-flight call keeps the slot
  // through its trailing comma + closer (the after-closer window), a
  // COMPLETE call past its closer is silent (never-wrong), a
  // zero-param call answers the bare label with no slot, and the src
  // lane answers on text the stored doc never saw.
  console.log('\n[6b] the signature bubble: the verbatim label + the active slot');

  {
    const mixCase = all.find((x) => x.id === 'when-exhaustive');
    const mixSrc = mixCase.source;
    const mixUri = 'file:///smoke/when-exhaustive.rut';
    const ls = mixSrc.split('\n');
    const callLine = ls.findIndex((l) => l.includes('log.info(mix('));
    const call = ls[callLine];
    const sigAt = (src, line, col) =>
      lsp.signatureHelp(mixUri, line, col, src);
    const slotOf = (h) => {
      if (!h) return null;
      const sig = h.signatures[h.activeSignature ?? 0] ?? h.signatures[0];
      return { label: sig.label, active: h.activeParameter ?? null };
    };

    // the stored-lane sanity: the doc the analyze loop already stored
    // answers exactly what the src lane answers (the answer rides the
    // call's own source either way)
    await lsp.analyze(mixUri, mixSrc);
    const atParen = slotOf(await sigAt(mixSrc, callLine, call.indexOf('mix(') + 'mix('.length));
    check(
      atParen !== null &&
        atParen.label === 'function mix(a: Color, b: Color) -> str' &&
        atParen.active === 0,
      'the call head answers the VERBATIM label with slot 0',
      JSON.stringify(atParen),
    );
    const atComma = slotOf(await sigAt(mixSrc, callLine, call.indexOf(',') + 1));
    check(
      atComma !== null &&
        atComma.label === 'function mix(a: Color, b: Color) -> str' &&
        atComma.active === 1,
      'the comma advances the slot to 1',
      JSON.stringify(atComma),
    );
    check(
      (await sigAt(mixSrc, callLine, call.indexOf(')') + 1)) === null,
      'the COMPLETE call past its closer is silent (never-wrong)',
    );
    check(
      (await sigAt(mixSrc, callLine, call.indexOf(';') + 1)) === null,
      'the `;` past the call answers null (the bubble self-closes)',
    );

    // the in-flight window the drive rides, typed fresh at the end of
    // a buffer: `mix(Red,` -> slot 1, `mix(Red,)` -> slot 1 KEPT
    // through the trailing comma + closer (the src rides every call —
    // the stored doc never saw these parens)
    const head = 'enum Color { Red, Green, Blue }\n\nfunction mix(a: Color, b: Color) -> str {\n    return \"x\";\n}\n\noffer function main() {\n    mix(';
    const typed = (tail) => head + tail;
    const lastLine = (src) => src.split('\n').length - 1;
    const inFlight = slotOf(await sigAt(typed('Color::Red,'), lastLine(typed('Color::Red,')), typed('Color::Red,').length));
    check(
      inFlight !== null && inFlight.active === 1,
      'the in-flight call after `,` answers slot 1 (the src lane)',
      JSON.stringify(inFlight),
    );
    const kept = slotOf(await sigAt(typed('Color::Red,)'), lastLine(typed('Color::Red,)')), typed('Color::Red,)').length));
    check(
      kept !== null &&
        kept.label === 'function mix(a: Color, b: Color) -> str' &&
        kept.active === 1,
      'the `)` KEEPS the slot through the closer (the after-closer window)',
      JSON.stringify(kept),
    );

    // the zero-param call: the bare label, NO slot (the bubble renders
    // no bold piece)
    const zeroSrc = 'function mk() -> i32 {\n    return 1;\n}\noffer function main() {\n    let v = mk()';
    const zero = slotOf(await lsp.signatureHelp('file:///smoke/zero.rut', 4, zeroSrc.length, zeroSrc));
    check(
      zero !== null &&
        zero.label === 'function mk() -> i32' &&
        zero.active === null,
      'the zero-param call answers the bare label with NO active slot',
      JSON.stringify(zero),
    );
  }
}

// ---- 7. THE DEP LANE (phase 6): the packages ride the manifest+prime-door+
// walk through the demo's OWN pieces — MemoryEnv (the virtual
// workspace), the pin table, the rendered manifest/lock, and the
// ONE prime door (`installDep` — the resolved rows land in the wasm
// face's store; no layout is derived in TS) — over the SHIPPED
// public/rut-lsp.wasm, offline: flow is packed live from `pkgs/flow/rut`
// through the one CLI packer and myhost comes from the relocated
// `crates/rut-lsp/tests/fixtures/myhost.zip` fixture. ----

console.log('\n[7] the dep lane: live-packed boot over the primed store (offline fixture)');

{
  const REPO = join(DEMO, '..');
  const flowTmp = mkdtempSync(join(tmpdir(), 'rut-smoke-flow-'));
  let flowBytes;
  try {
    const flowZip = join(flowTmp, 'flow.zip');
    execFileSync(
      'cargo',
      [
        'run',
        '--quiet',
        '--manifest-path',
        join(REPO, 'Cargo.toml'),
        '-p',
        'rut-cli',
        '--bin',
        'rut',
        '--',
        'pack',
        join(REPO, 'pkgs', 'flow', 'rut'),
        '-o',
        flowZip,
      ],
      { cwd: REPO, stdio: ['ignore', 'ignore', 'inherit'] },
    );
    flowBytes = exactAB(readFileSync(flowZip));
  } finally {
    rmSync(flowTmp, { recursive: true, force: true });
  }
  const myhostZipPath = join(REPO, 'crates', 'rut-lsp', 'tests', 'fixtures', 'myhost.zip');
  const readZip = (n) =>
    n === 'flow' ? flowBytes : exactAB(readFileSync(myhostZipPath));

  // the browser boot, offline: the lsp boots FIRST (the prime door is
  // an ABI call), then flow (a pin-table row) + myhost (the custom-dep
  // fixture outside the pin table) resolve through it
  const env = new api.MemoryEnv();
  const notes = [];
  env.onNotify = (m) => notes.push(m);
  const manifestRows = [];
  const lockRows = [];
  const dep = await api.RutLsp.boot(async () => exactAB(readFileSync(LSP_ARTIFACT)), env);
  for (const pin of api.STD_PINS.filter((p) => p.name === 'flow')) {
    const bytes = readZip(pin.name);
    const sha = await api.sha256Hex(bytes);
    check(
      /^[0-9a-f]{64}$/.test(sha),
      `${pin.name}: the live packed source zip hashes to a pin`,
      sha,
    );
    const name = await api.installDep(dep, pin.url, bytes, sha, pin.name);
    manifestRows.push({ name, url: pin.url });
    lockRows.push({ pkg: name, url: pin.url, sha256: sha });
  }
  const myhostUrl = 'https://cdn.jsdelivr.net/gh/hpp2334/rut/example/myhost.zip';
  const myhostBytes = readZip('myhost');
  const myhostSha = await api.sha256Hex(myhostBytes);
  const myhostName = await api.installDep(dep, myhostUrl, myhostBytes, myhostSha, 'myhost');
  check(myhostName === 'myhost', 'the custom dep names itself off its own manifest', myhostName);
  manifestRows.push({ name: myhostName, url: myhostUrl });
  lockRows.push({ pkg: myhostName, url: myhostUrl, sha256: myhostSha });
  // the prime door's own law: a row that does not vouch 64 hex
  // REJECTS — loud, and the store stays untouched (the good myhost
  // row above survives)
  let refused = 'no throw';
  try {
    await api.installDep(dep, myhostUrl, myhostBytes, 'nothex', 'myhost');
  } catch (e) {
    refused = String(e && e.message ? e.message : e);
  }
  check(
    /sha256/.test(refused),
    'the prime door refuses a row whose sha is not 64 hex',
    refused,
  );
  // a declared row whose store entry never landed: the honest refusal
  const ghostUrl = 'https://cdn.jsdelivr.net/gh/hpp2334/rut/example/ghost.zip';
  manifestRows.push({ name: 'ghost', url: ghostUrl });
  lockRows.push({ pkg: 'ghost', url: ghostUrl, sha256: myhostSha });

  env.setFile(api.MANIFEST_PATH, api.renderManifestText(manifestRows));
  env.setFile(api.LOCK_PATH, api.renderLockText(lockRows));
  env.setFile(api.PLAYGROUND_DOC, 'offer function main() {\n}\n');

  const table = await dep.parseManifest(api.renderManifestText(manifestRows));
  check(!table.error, 'the rendered manifest parses', JSON.stringify(table));
  const wout = await dep.resolveDeps(['/playground']);
  check(
    !wout.error && wout.missing.length === 1 && wout.missing[0].url === ghostUrl,
    'the walk mounts the store rows and refuses exactly the absent one',
    JSON.stringify(wout),
  );
  check(
    notes.some((n) => n.includes('dep `ghost`')),
    'the refusal hints once through the notify lane',
    JSON.stringify(notes),
  );

  // the mounted world answers through the project doc — the clause
  // completion inside an import edge's braces offers the target's
  // exported surface, and the specifier lane offers the mounted deps
  const clause = 'import {\n} from "flow";\noffer function main() {\n}\n';
  const items = await dep.complete(api.PLAYGROUND_DOC, 0, 'import {'.length, clause);
  check(
    items.some((i) => i.label === 'Flow'),
    'the mounted flow answers `import { ⏐ } from "flow"` with Flow',
    JSON.stringify(items.map((i) => i.label)),
  );
  const hostItems = await dep.complete(
    api.PLAYGROUND_DOC,
    0,
    'import {'.length,
    'import {\n} from "myhost";\noffer function main() {\n}\n',
  );
  check(
    hostItems.some((i) => i.label === 'legacy_ping'),
    'the CUSTOM dep (myhost) mounts and completes its own rows',
    JSON.stringify(hostItems.map((i) => i.label)),
  );
  check(
    hostItems.some((i) => i.label === 'net'),
    'the custom dep completes its namespace row (the barrel surface)',
    JSON.stringify(hostItems.map((i) => i.label)),
  );
  const specItems = await dep.complete(
    api.PLAYGROUND_DOC,
    0,
    'import { Flow } from "fl'.length,
    'import { Flow } from "fl\noffer function main() {\n}\n',
  );
  check(
    specItems.some((i) => i.label === 'flow'),
    'the specifier lane offers the mounted dep for a bare prefix',
    JSON.stringify(specItems.map((i) => i.label)),
  );

  // the custom dep CHECKS too (the host mod tree lowers — not inert):
  // a use of its flat row compiles clean over the mounted world
  const hostUse = await dep.analyze(
    api.PLAYGROUND_DOC,
    'import { legacy_ping } from \"myhost\";\noffer function main() {\n    let ok = legacy_ping();\n}\n',
  );
  check(
    hostUse.diags.length === 0,
    'the custom host dep type-checks through the mounted tree',
    JSON.stringify(hostUse.diags.map((d) => d.message)),
  );

  // the check lane lights for the project doc: a type error squiggles
  // (parse-only would stay silent — the walk's stamp is the difference)
  const bad = 'import { Flow } from \"flow\";\noffer function main() {\n    let x = 1 + \"nope\";\n}\n';
  const a = await dep.analyze(api.PLAYGROUND_DOC, bad);
  check(
    a.diags.some((d) => d.message.includes('operands must have equal width')),
    'the doc compiles against the mounted world — a type error squiggles',
    JSON.stringify(a.diags.map((d) => d.message)),
  );
  // and the happy path: the same doc over a clean use carries NO check diag
  const clean = await dep.analyze(
    api.PLAYGROUND_DOC,
    'import { Flow } from \"flow\";\noffer function main() {\n    let f: Flow<i32> = Flow::new(function (emit: function(i32) -> bool) -> nil { });\n}\n',
  );
  check(
    clean.diags.length === 0,
    'a clean doc over the mounted world carries zero diagnostics',
    JSON.stringify(clean.diags.map((d) => d.message)),
  );
}

// ---- verdict ----

console.log(`\nsmoke: ${passes} passed, ${failures} failed`);
if (failures > 0) {
  console.error('THE SMOKE IS RED — a case that does not really run is not done.');
  process.exit(1);
}
console.log('THE SMOKE IS GREEN — every case really ran; the resume really resumed; the highlight really classifies through the binding.');
