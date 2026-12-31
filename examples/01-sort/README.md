# 01-sort — a Rust app that embeds rut

The second **runnable** host example (after
[`00-todolist`](../00-todolist/)): five sorting algorithms in rut,
driven from Rust through one `offer function` dispatcher.

The split:

| file | role |
|---|---|
| `src/index.rut` | **the rut part** — insertion / bubble / selection (loop-shaped) + quicksort / merge sort (recursion, in-place vs. out-of-place), a deterministic `fill`, and the `offer function` surface the host calls. No `main` — it's a library |
| `src/main.rs` | **the Rust part** — the embedder: pack, compile, convert to `EngineInput`, build the native wasmtime engine, call the offers |
| `tests/session.rs` | asserts every algorithm, edge cases, cross-algorithm agreement, and trap cleanliness; runs with `cargo nextest run -p sort` |

## Run it

```sh
cargo run -p sort                # from the repo root
```

Output (abridged):

```
fill(16, seed=42): [798, 893, 208, 375, 746, 353, 452, 555, ...]
  insertion true  [...]
  bubble    true  [...]
  selection true  [...]
  quick     true  [...]
  merge     true  [...]
sort(bogus) = "unknown algorithm: bogus"
fuel used: <checkpoints> of 500000000
```

## The design

**Plain text is the crossing state; the data never leaves rut.**
`[int32]` cannot cross the host boundary (the [value
boundary](../../docs/src/reference/value-boundary.md) — enforced on
`offer function` signatures at compile time), so the bank is a
comma-separated `int32` list in a `string`. Results come back three ways:

- `serialize(state) -> string` — a JSON array, `[1, 2, 3]`: one string
  crosses, so a whole result is one host-side compare
- `get(state, i) -> int32` — element-by-element, `0` past the end
  (`has(state, i) -> boolean` is the membership probe)
- `is_sorted(state) -> boolean` — the verdict

## What it demonstrates

- **recursion** — quicksort (in-place partitioning) and merge sort
  (out-of-place `push`-built halves merged back through the shared
  handle); each call pays a fuel checkpoint
- **`when` on strings** — `sort(state, algo)` dispatches on the algorithm
  name via string-literal pattern arms; unknown names come back as an
  ordinary `string` answer (the `"unknown algorithm: …"` message), not a trap
- **mutable by default; `const` is the opt-out** ([modules and
  visibility](../../docs/src/reference/modules-and-visibility.md)) —
  every algorithm takes `xs: ?[int32]` and writes through the shared
  handle: there is no `mut` head to earn, a binding is reassignable and
  writable-through unless spelled `const` (and that opt-out is shallow —
  reassignment only, writes through the binding stay legal)
- **wrapping escapes** ([primitive
  types](../../docs/src/reference/primitive-types.md)) — `fill`'s LCG
  runs on `&*`/`&+` so the uint32 math never traps (plain `*` — and `<<` —
  would)
- **budgets** ([resource limits and
  fuel](../../docs/src/reference/resource-limits.md)) — the run executes
  under fuel + heap limits, and `main.rs` prints fuel per algorithm:
  quick < insertion < selection < bubble, as it should be
- the executable surface — structs, `?T` optionals, `for`/`while`,
  short-circuit `&&`, f-strings, the wrapping methods
  (`wrapping_mul`/`wrapping_add`)
