# benches — rut vs QuickJS vs V8

Cross-runtime benchmarks for **speed** and **memory**: the rut engine
(this repo) against [QuickJS-ng](https://github.com/quickjs-ng/quickjs)
(vendored) and V8 (the system `node`).

The point is not to win. rut compiles a program to one structured core
wasm module plus the shared `rut-runtime` module and executes it on the
native **wasmtime** engine (Cranelift JIT by default) with a
self-managed reference-counted heap inside the guest's linear memory.
QuickJS is an optimizing JavaScript interpreter and V8 runs its own
JIT; the suite measures where rut stands today and gives every future
optimisation a before/after number.

## Layout

```
benches/
├── run.mjs                 # the runner: node benches/run.mjs
├── README.md               # this file
├── tools/
│   ├── quickjs-ng/         # vendored engine (git submodule, pinned)
│   └── build-quickjs.sh    # gcc build → benches/.tools/qjs
├── probe/                  # rut-bench-probe: in-process compile/run probe
├── workloads/
│   ├── NAME/               # the rut program: a module dir (`rut.jsonc` +
│   │                       # `src/index.rut`; mounts its own deps when it
│   │                       # has any), runs like `rut run <dir>`
│   ├── NAME.js             # the identical program for node + qjs
│   └── expected.json       # canonical reference checksums (verified)
└── results/                # generated reports (gitignored)
```

The probe compiles the workload through the driver/session chain
(source-only: `Bundle` + `Session::compile` → `Emitted` → `EngineInput`),
then boots a fresh `rut-wasmtime` engine per iteration under a fixed
`ProviderPolicy` and `Limits` (`fuel = 0` uncapped by default, or
`--fuel N` checkpoint units; `--heap-bytes N`), calls the `main` offer,
drives pending work, and prints one JSON object:

```json
{"workload":"…","checksum":"…","iters":5,"compile_ms":…,
 "exec_ms":[…],"exec_min_ms":…,"exec_median_ms":…,"fuel":…,
 "heap_peak_bytes":…,"trapped":null}
```

`fuel` is the **checkpoint count** (compiler-inserted function-entry/loop
ticks plus runtime loop checkpoints — coarse host-budget units, not an
op count); `heap_peak_bytes` is the runtime's accounted heap high-water
inside the guest linear memory.

The probe embeds the provider-bearing `ink` package and the pure-rut
`json` package through the ONE packer's build door (`embed_zip` in
`probe/build.rs`), and runs under the default `ProviderPolicy` (the ink
package's wasi component carries its host rows). The runner executes the
rut workload through the probe binary; the JS twins run under `node` and
the vendored `qjs`.

## Prerequisites

- **stable Rust `1.100.0`** (the repo's `rust-toolchain.toml` pin;
  `scripts/preflight-toolchains.sh` verifies tools/targets),
- `node` (V8 — any recent version),
- a C compiler (`gcc`) to build the vendored QuickJS,
- GNU `/usr/bin/time` for peak-RSS measurement (optional; timing still works).

QuickJS is **not** taken from the system. It is vendored as a submodule
pinned to **quickjs-ng v0.16.2** and built locally on first run:

```sh
git submodule update --init benches/tools/quickjs-ng   # if cloning fresh
bash benches/tools/build-quickjs.sh                    # → benches/.tools/qjs
```

The runner does both automatically.

## Running

```sh
node benches/run.mjs                    # everything, 3 reps + 1 warmup
node benches/run.mjs --runtime rut,qjs  # subset
node benches/run.mjs --workload nbody   # one workload
node benches/run.mjs --quick            # fewer reps
node benches/run.mjs --json benches/results/run.json \
                     --md   benches/results/run.md \
                     --csv  benches/results/run.csv
node benches/run.mjs --list             # list workloads
node benches/run.mjs --help
```

Common options: `--repeats N`, `--warmup N`, `--probe-iters N`,
`--timeout SEC`, `--no-probe`, `--no-build`. A full suite run takes a
minute or two (`--workload`, `--quick` and `--repeats 1` are useful
while iterating).

## Workloads

Every pair computes the same thing and prints one `CHECKSUM …` line. The
runner checks the checksum two ways: against the other runtimes **and**
against the reference in `workloads/expected.json`.

| Workload | Stresses | Scale | Canonical reference |
|---|---|---|---|
| `empty` | process/compile startup floor | — | none |
| `sieve` | `[int32]` + tight integer loops | limit 500 000 | π(500000) = `41538` |
| `quicksort` | recursion, in-place array mutation | n = 10 000 | sorted-array hash `653905516` |
| `matrix-mul` | flat `[float64]` multiply-add | n = 64 | `1609836480` |
| `mandelbrot` | `float64` control flow | 100 × 75, 200 iters | escape-count `376659` |
| `fannkuch` | permutations, array churn | n = 7 | checksum 228, max-flips 16 → `228016` |
| `nbody` | `float64` integration + `sqrt` | 1000 steps | energy `-0.16908760523460628` |
| `spectral-norm` | `float64` power iteration + `sqrt` | n = 150 | `1.274222872607514` |
| `binary-trees` | RC allocation/drop churn | depth 14 | 2¹⁵−1 nodes = `32767` |
| `fasta` | string building (`f""` accumulation) | n = 10 000 | `15246:10000` |
| `intloop` | integer arith + loop checkpoints | 5M iters | `628038624` |
| `floatloop` | float64 mul/add + loop checkpoints | 2M iters | `1107013.7297975053` |
| `call` | call/return/entry checkpoint overhead | fib(28) | `317811` |
| `alloc` | record allocation/RC churn | 2M records | `1385447424` |
| `array` | growable-sequence churn (`[int32]` against a JS `Array`) | n = 1 000 000 | checksum `1000000000000` |
| `nmapset-int` | `map<int32, int32>` put/replace/get/remove churn | n = 100 000 | `734932704` |
| `nmapset-str` | `map<string, int32>` keyed churn | n = 50 000 | `1264308351` |
| `nmap-hashset` | `map<int32, nil>` set churn | n = 100 000 | `21500055` |
| `nmap-knucleotide` | k-mer counting over `map<string, int32>` | seq = 200 000 | `2198604` |
| `json-decode` | char-split + parser minting one `opaque` box per value, downcast fold | doc ~204 KB, reps 3 | `4502015958359127277` |
| `json-roundtrip` | the `json` package's reflection walker decode+encode over typed rows | doc ~204 KB, reps 3 | `1960875332163557684` |
| `kmer-view` | k-mer counting over the primitive `map<string, int32>` with string-slice keys | seq = 200 000 | `2198604` (same as `nmap-knucleotide`) |
| `strview` | churn with keys carved as fixed-width windows of one parent string | n = 50 000, parent 600 000 chars | `1264308351` |
| `u64loop` | 64-bit wrapping mul/add + shift-xor mix in a hot loop (rut-only row, no JS twin) | 5M iters | `3233084592993726820` |
| `mathhost` | float `abs`/`min`/`max`/`signum` members in a hot loop | 1M × 4 calls | `3500000` |
| `refvals` | record-valued map `map<int64, Pt>`: alias write-through + growth sweep | n = 100 000 | `140052990000` |
| `checkedadd` | the `(T, ok)` pair economy through a helper fn | 10M checked ops | `-10015207202` |

`sieve`, `quicksort`, `matrix-mul`, `mandelbrot`, `fannkuch`, `nbody` and
`spectral-norm` follow the standard algorithms (fannkuch and nbody to the
benchmarks-game definitions); `binary-trees` and `fasta` are adaptations.
The map workload rows stress the ambient primitive `map<K, V>` (a set is
`map<K, nil>`); the rut sides ship as module dirs and mount only the
logger package `ink` when they log. V8's `Map`/`Set` are
inline-cache-optimized and QuickJS has its own fast paths — these rows
are not expected to be a win; they measure rut's own table.

## Results and honest reporting

Results are emitted as JSON/Markdown/CSV under `benches/results/` from
`run.mjs`; `--no-probe` skips the in-process build/exec probe. Compare
numbers only at the same commit, toolchain, and machine — and treat
wall-clock deltas inside the run-to-run noise band as noise, not a
regression or a win. Keep `expected.json` immutable across
optimisations: checksum parity is the gate, fuel/heap are re-measured
telemetry.
