# 01 — Sort

The second runnable host example, in the shape of
[00 — Todolist](00-todolist.md): five sorting algorithms in rut —
insertion, bubble, and selection (loop-shaped), plus quicksort and
merge sort (recursion, in-place vs. out-of-place) — driven from Rust
through **one** `offer function` dispatcher. Where 00 is about the boundary,
this one is about the language: recursion, `when` on strings, the
const-binding law, wrapping arithmetic, and visible fuel budgets.

## Run it

```sh
cargo run -p sort          # from the repo root
cargo test -p sort         # every algorithm, edge cases, cross-agreement
```

The run sorts a deterministic pseudo-random bank with every algorithm
and prints the result plus the fuel delta per algorithm:

```text
fill(16, seed=42): [798, 893, 208, 375, 746, 353, 452, 555, ...]
  insertion true  fuel   <n>  [...]
  bubble    true  fuel   <n>  [...]
  selection true  fuel   <n>  [...]
  quick     true  fuel   <n>  [...]
  merge     true  fuel   <n>  [...]
sort(bogus) = "unknown algorithm: bogus"
fuel used: <n> of 500000000
```

The fuel column is the demo's quiet joke: quick < insertion <
selection < bubble, exactly as the textbooks promise — and the engine
counts checkpoints for you.

## Code tour

### State crosses as a string handle

The example keeps its offer surface text-based: the bank is encoded as a
comma-separated `int32` list in a `string` — or serialized into one JSON array
string, so the host asserts an entire sort in one compare. `string` crosses
as a `RutStringHandle` snapshot (`.as_str()` borrows, `.to_string()` copies);
an offer may instead take `[int32]` directly as a shared
`RutArrayHandle<i32>`. `serialize` is verbatim, plus a `main` that renders
a small bank the way `serialize` does, so the block runs on its own:

```rut
import { Logger } from "ink";

function render_ints(xs: [int32]) -> string {
    let out = "[";
    for (let i = 0; i < xs.length(); i += 1) {
        if (i > 0) {
            out = f"{out}, ";
        }
        let v = xs[i]; out = f"{out}{v}";
    }
    return f"{out}]";
}

offer function main() {
    let log = Logger::new("sort");
    let v2 = render_ints([5, 2, 9, 2]); log.info(f"serialized: {v2}");
}
```

```text
serialized: [5, 2, 9, 2]
```

`get(state, i)` / `has(state, i)` read element-by-element, `len(state)`
is the element count, and `is_sorted(state)` returns the verdict.

### The dispatcher: `when` on strings, errors as values

Every algorithm sits behind a single string-keyed offer function. Unknown names
are an ordinary value, not a trap — the empty string means success:

```rut
offer function sort(state: string, algo: string) -> (string, string) {
    let xs = parse_ints(state);
    let unknown = false;
    when (algo) {
        "insertion" -> { insertion_sort(xs); },
        "bubble"    -> { bubble_sort(xs); },
        "selection" -> { selection_sort(xs); },
        "quick"     -> { quicksort(xs, 0, xs.length() - 1); },
        "merge"     -> { merge_sort(xs); },
        else        -> { unknown = true; },
    }
    if (unknown) {
        return ("", f"unknown algorithm: {algo}");
    }
    return (encode_ints(xs), "");
}
```

`when` with string-literal arms is the general dispatch idiom — see
[Control flow and when](../reference/control-flow.md). The `(T, err)`
pair crosses typed field by field.

### Deterministic input in one call

`fill(n, seed)` builds `n` pseudo-random values from a linear-congruential
generator and returns the encoded state, so sizing a benchmark input is
one host round-trip, not one per element. The uint32 math must **wrap**, and
rut makes that explicit — plain `*` traps on overflow. The offer function is
verbatim, with a `main` that fills and prints what one call produces:

```rut
import { Logger } from "ink";

function encode_ints(xs: [int32]) -> string {
    let out = "";
    for (let i = 0; i < xs.length(); i += 1) {
        if (i > 0) { let v = xs[i]; out = f"{out},{v}"; }
        else { let v2 = xs[i]; out = f"{v2}"; }
    }
    return out;
}

offer function fill(n: uint32, seed: uint32) -> string {
    let fresh: [int32] = [];
    let x = seed | 1;         // the LCG needs an odd state
    for (let i = 0; i < n as int32; i += 1) {
        x = (x.wrapping_mul(1664525)).wrapping_add(1013904223);
        fresh.push((x % 1000) as int32);
    }
    return encode_ints(fresh);
}

offer function main() {
    let log = Logger::new("sort");
    let v3 = fill(8, 42); log.info(f"fill(8, seed=42): {v3}");
}
```

```text
fill(8, seed=42): 798,893,208,375,746,353,452,555
```

The wrapping family (`wrapping_mul`, `wrapping_add`, `wrapping_shl`)
is the honest spelling of two's-complement arithmetic — the
[playground corpus](playground-corpus.md) has a whole `checked-arith`
case on the contrast.

### Recursion under fuel

Quicksort partitions in place; merge sort builds out-of-place halves
and merges back through the shared handle. Both are plain recursive
functions — recursion costs fuel at function-entry checkpoints
([the execution engine](../core-concepts/the-engine.md)):

```rut
function quicksort(xs: ?[int32], lo: int32, hi: int32) {
    if (lo >= hi) {
        return;
    }
    let p = partition(xs, lo, hi);
    quicksort(xs, lo, p - 1);
    quicksort(xs, p + 1, hi);
}
```

Note the plain parameter heads: arrays are handles, so an in-place
swap inside a call is shared with the bank — and **writing** through
the handle is the default, no header spelling required. Parameters are
mutable like any `let` binding; `const` is the only opt-out, and it
gates a binding's own reassignment, never the write-through. That is
the const-binding law, and every
algorithm in this file rides it
([Modules and visibility](../reference/modules-and-visibility.md)).

### The embedder's sweep

`src/main.rs` drives the sweep over one wasmtime engine and prints the
fuel deltas, which is how the table above gets its numbers:

```rust
let state: rut_host::RutStringHandle = engine.call_offer("fill", (16u32, 42u32)).unwrap();
println!(
    "fill(16, seed=42): {}",
    engine
        .call_offer::<_, rut_host::RutStringHandle>("serialize", (state.clone(),))
        .unwrap()
        .as_str()
);
for algo in ["insertion", "bubble", "selection", "quick", "merge"] {
    let (sorted, err): (rut_host::RutStringHandle, rut_host::RutStringHandle) = engine
        .call_offer("sort", (state.clone(), rut_host::RutStringHandle::from(algo)))
        .unwrap();
    assert!(err.is_empty());
    let ok: bool = engine.call_offer("is_sorted", (sorted.clone(),)).unwrap();
    let rendered: rut_host::RutStringHandle = engine.call_offer("serialize", (sorted,)).unwrap();
    println!("  {algo:<9} {ok}  {}", rendered.as_str());
    println!("  fuel used: {}", engine.fuel_used());
}
```

## Takeaways

- Same host pattern as [00 — Todolist](00-todolist.md), one offer function
  richer: a single string-keyed dispatcher keeps the `offer function`
  surface small.
- `string` crosses as a `RutStringHandle` snapshot (`.as_str()` borrows,
  `.to_string()` copies); a serialized JSON string makes a whole result
  one host-side compare, while `[T]` itself can cross as a shared
  `RutArrayHandle` when the offer asks for it.
- Errors are values: an unknown algorithm comes back as a string, not
  a trap.
- Mutation is the default and `const` is the shallow opt-out — and the
  wrapping arithmetic family is explicit about overflow.
- Fuel budgets make algorithmic differences visible from the host,
  for free.

Deep-dives: [the execution engine](../core-concepts/the-engine.md)
explains what a checkpoint counts; [02 — Digest](02-digest.md) takes the
same run shape to the byte level.
