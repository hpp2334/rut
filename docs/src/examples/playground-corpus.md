# The playground corpus

The classics: eighteen short, self-contained rut programs in
`demo/src/examples/` that the web playground offers in its picker and
runs in your browser. They are not copies — the playground imports
the `.rut` files **raw**, so what you edit there is what this repo
ships. The classics are the fastest way to see the language surface
in working code: algorithms first, then the language-surface tours,
then the memory shapes. The same order is the playground's.

## Run it

The playground itself:

```sh
cd demo && npm run dev      # serve the playground locally
# or use the deployed instance: https://playground.rut.hpp2334.com
```

Pick a case and press run — and the classics shown in the tour below
run in the book too, on their ▶ buttons. The gates that keep the
corpus honest:

```sh
cargo nextest run -p rut-cli --test playground   # from the repo root — the native gate
cd demo && npm run smoke                         # the wasm gate, headless
```

Concretely:

- `cargo nextest run -p rut-cli --test playground` compiles **and runs**
  every classic through the full pipeline natively (wasmtime engine) — a
  compile failure or a trap fails the gate.
- `cd demo && npm run smoke` builds the demo bundle (wasm included)
  and drives every case through the same outer wasm module and wasmi
  engine, headless.

Both gates drive the same sources through the same emitted guest module —
native wasmtime and browser wasmi — so a classic that stops running
cleanly fails in CI, not in front of a reader.

## The eighteen cases

| Case | Demonstrates | First line it prints |
|---|---|---|
| `sieve` | Sieve of Eratosthenes — flat `[uint8]`/`[int32]` primitive buffers | `25 primes up to 100, last=97` |
| `quicksort` | in-place `[int32]` mutation (handles, shared with the caller), recursion | `sorted: 1 2 2 3 5 7 8 9` |
| `matrix-mul` | flat `[float32]` hot loops — unboxed buffers, no per-element refcounts | `out[0]=21 out[last]=107` |
| `structs` | struct-method construction (`new`/`from`), `Self {}`, member `public` + sealing | `count=2 area=12` |
| `closures-generics` | anonymous functions (block bodies), monomorphized generics, function types, capture | `add=3 area=3.1415927 sum=6` |
| `records` | reference semantics (sharing by default), `==` on records is cell identity — the field-wise compare is spelled by hand | `len=6.324555320336759 color=16711935 area=6` |
| `literals` | numeric suffixes, plain/raw/format strings, growable `[T]`, bytes buffers | `a=10 e=1.5 d64=1.5 ch=h p.x=1 zero[0]=9 len=3 bin=64` |
| `checked-arith` | `wrapping_*` wraps two's-complement, `checked_*` answers the `(T, boolean)` tuple | `wrap=4 under=255` |
| `string-views` | O(1) slice views (a slice IS a string), codepoints — `s.code_at` / `string::from_code` | `word=world len=5 eq=true` |
| `bytes` | the binary primitive — the gated codec functions (`encode_utf8`/`decode_utf8`), no copy member | `round=true octets=8 chars=8` |
| `opaque` | `opaque` / `opaque::downcast::<T> -> ?T` — erasure and checked recovery | `point 1 2` |
| `when` | `when` pattern expressions over enums, exhaustiveness | `small` |
| `if-expr` | the if ATOM — `if (cond) { x } else { y }` as an expression — and block tails (implicit return) | `95: hi grade=20` |
| `maps` | the keyed-collection lane — the primitive `map<K, V>` (a set is `map<K, nil>`), keys admitted by the compile-time key set | `rut=3 runs=1` |
| `node-cycle` | strong cycles keep cells alive — the program's responsibility | `head.next alive: true` |
| `tree` | recursive structs (`?Node` nullable fields), composite fields as handle slots | `nodes=15` |
| `weak-cache` | the cache/observer shape over strong refs — the cache retains every entry, so a hit lives as long as the cache (`Weak<T>` is the landed tool for dropping that retain) | `held: true id=1` |
| `type-aliases` | transparent aliases, bound-only unions, inline `requires` at the call site | `trip=1500 plain=1500 ridge/trench kind=trench` |

Output goes through `ink`'s `Logger` (the `log.info` lines above) —
the same logging surface the packages use
([builtin and the packages](../reference/packages.md)).

## Code tour

### A classic, whole

`demo/src/examples/quicksort/src/index.rut` is the archetype — imports, one
algorithm, one log line — and the shared-handle mutation law in
action (the sort writes through the caller's vec). Verbatim, so what
runs here is exactly what the playground edits:

```rut
// Quicksort — in-place [int32] mutation (arrays are handles: the
// mutation is shared with the caller), recursion, explicit conversions.

import { Logger } from "ink";

function swap(xs: [int32], a: int32, b: int32) {
    let t = xs[a];
    xs[a] = xs[b];
    xs[b] = t;
}

function partition(xs: [int32], lo: int32, hi: int32) -> int32 {
    let pivot = xs[hi];
    let i = lo - 1;
    for (let j = lo; j < hi; j += 1) {
        if (xs[j] <= pivot) {
            i += 1;
            swap(xs, i, j);
        }
    }
    swap(xs, i + 1, hi);
    return i + 1;
}

function quicksort(xs: [int32], lo: int32, hi: int32) {
    if (lo >= hi) { return; }
    let p = partition(xs, lo, hi);
    quicksort(xs, lo, p - 1);
    quicksort(xs, p + 1, hi);
}

offer function main() {
    let log = Logger::new("sort");
    let xs = [5, 2, 9, 1, 7, 3, 8, 2];   // the array literal — growable
    quicksort(xs, 0, xs.length() - 1);

    let out = "";
    for (let i = 0; i < xs.length(); i += 1) {
        let v = xs[i]; out = f"{out}{v} ";      // rebinding `out`; the f-string form builds in place
    }
    log.info(f"sorted: {out}");
}
```

```text
sorted: 1 2 2 3 5 7 8 9 
```

(The line above ends with the trailing space the program builds —
one after every element — kept byte-for-byte.)

Compare with [01 — Sort](01-sort.md): same algorithm, no host — run
it here and compare with the fuel-counted host sweep.

### Erasure and checked recovery, in one screen

The `opaque` case is the reference for the erasure primitive —
`opaque(v)` forgets the static type, `opaque::downcast::<T>` answers the
nullable, and the recovery's check is the box's payload question
([opaque — erasure and downcast](../reference/opaque.md)). The case's
`erase_and_recover` verbatim, with its two payload types and a `main`
so it runs in place:

```rut
import { Logger } from "ink";

struct Point { public x: float32; public y: float32 }
enum Flavor { Sweet, Sour }

function erase_and_recover() {
    let log = Logger::new("opaque");
    let box1 = opaque(Point { x: 1, y: 2 });    // erasure = type-call;
    let box2 = opaque(Flavor::Sour);             // zero-copy (shares the cell)
    let box3 = opaque("hello");

    let p = opaque::downcast::<Point>(box1);       // ?Point — the nullable
    when (p != nil) {
        true -> { let v = p!.x; let v2 = p!.y; log.info(f"point {v} {v2}"); },
        else  -> { log.info("point: nil"); },
    }
    let wrong = opaque::downcast::<int32>(box2);     // wrong type: nil, no trap
    let v3 = opaque::downcast::<Flavor>(box2) != nil; let v4 = wrong == nil; log.info(f"sour? {v3} wrong? {v4}");
    let v5 = opaque::downcast::<string>(box3) != nil; log.info(f"string recovers: {v5}");   // the box's payload question is downcast's — check and recovery in one spelling
}

offer function main() {
    erase_and_recover();
}
```

```text
point 1 2
sour? true wrong? true
string recovers: true
```

### How a case is wired

Each classic is registered in `demo/src/examples/index.ts` — an id, a
blurb, and the raw source, in the playground's order. The table above
quotes each case's first log line, and the tour's blocks run right
here — quicksort exactly as shipped. Two details worth noticing when
you browse: the corpus
is walked by the parser conformance test too (alongside `examples/`,
`pkgs/`, `crates/rut-driver/builtin/`, `benches/workloads`, and
`demo/src/examples` — every `.rut` file in the repo must parse clean),
and one quicksort log line ends with a trailing space the program
builds on purpose — run it above and look closely.

## Takeaways

- The classics are **live sources**, not string copies: the
  playground edits what the repo ships.
- Every case is exercised by **two gates** — native and wasm — over
  the same engine.
- Eighteen files cover the language surface in run-sized doses:
  algorithms, types and interfaces, strings and bytes, erasure, patterns,
  maps, and the memory shapes.
- When you change the language, these files are the first smoke test
  — and often the clearest place to demonstrate the change.

For the bigger, host-driven versions of the same ideas, start at
[00 — Todolist](00-todolist.md) and work up to
[06 — GitHub viewer CLI](06-github-viewer-cli.md).
