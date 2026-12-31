# Slicing and copy-on-write

`s.slice(from, to)` — the O(1) string slice. A slice is an ordinary
`string` cell sharing the original's refcounted block: no octets move or
copy; the new cell records a byte window on that block. Appending to a
string someone has sliced copies its own text first, so a slice never
observes mutation.

## Surface

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let s = "hello world";
    let w = s.slice(6, 11);        // "world" — no copy
    log.info(w);
}
```

```text
world
```

- `from`/`to` are **codepoint indices**, `from <= to <= s.length()`;
  bounds violations trap (same as an out-of-range index).
- The window is recorded internally in **byte offsets** — codepoint
  bounds are resolved once at slice time (a UTF-8 walk only when the
  string is non-ASCII).
- The result is an ordinary `string`: it prints, compares by content
  (`==`), iterates (`for (let c of w)`), renders in f-strings, and
  `length()` counts its own codepoints. **There is no separate view type
  on the surface** — a slice of a `string` *is* a `string`.
- Binding the slice shares it like every cell (see
  [By-reference and nullable](by-reference-and-nullable.md)); `string` has
  no clone — a materializing copy happens only where an operation needs
  one (the append fast path, the host crossing).

```rut
import { encode_utf8 } from "builtin";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let accented = "héllo!";
    let v = accented.length(); let v2 = encode_utf8(accented).length(); let v3 = accented.slice(1, 2); log.info(f"{v} {v2} {v3}");
}
```

```text
6 7 é
```

## The shared block

A slice mints an ordinary `string` cell over the same block as its parent:
the cell holds a window `{ block, off, len, cap }`, and the block header
carries the reference count.

- A slice charges only its own header (24 bytes) against the heap
  budget; the block is charged once and stays alive while any cell over
  it does. The last cell out refunds the block's charge and frees it
  (deterministic destruction).
- **Slice-of-slice stays on the block**: slicing a slice adds offsets on
  the same block, so reads never chain through parents.
- The ascii flag is inherited from the parent at slice time (a window of
  an ASCII string is ASCII).

## Reads go through, the append copies out

Every string operation reads the window transparently: content
equality, codepoint count, indexing, iteration, f-string rendering,
`encode`, and the host boundary (which copies the window's bytes out).

`string` has no write path on the surface. The engine's in-place append
fast path (the `out = f"{out}.."` accumulator) needs **sole ownership** of
the block: a string someone has sliced copies its own text into a fresh
block before its first append, leaving every slice unchanged —
`f"{s}!"` after `w = s.slice(..)` changes `s`, never `w`. Concatenating
a slice itself copies its bytes out — `f"{view}!"` yields a fresh
string. The accumulator is linear in the total output — builtin ships no
string-builder struct; across calls, collect the pieces in a `[string]` and
join once with `string::join` ([packages](packages.md)).

## Cost model

| Operation | Cost |
|---|---|
| `s.slice(a, b)` | O(1) — one small cell + one block reference (UTF-8 walk only for non-ASCII bounds) |
| read/compare/render a slice | O(window) — same as any string |
| concat out / the host crossing | O(window) — the materializing copy |
| parsing a 1 KiB line out of a 1 MiB buffer | one 32-byte cell, zero copies |

Digest-style workloads (splitting, tokenizing, windowing) stop copying
entirely; peak heap reports the buffer once instead of per-piece.

## `[T]` slices — a copy, paid on first write

`v.slice(from, to)` on `[T]` mints an ordinary `[T]` cell sharing the
receiver's block — O(1) for primitive-element arrays and `bytes`, and a
pointer pass (no copy) for a reference-element array, whose window
elements are retained. There is no `?[T]` box and no `!`: the result is
a plain `[T]`.

- reads: `w[i]`, `w.length()`, `for (let x of w)` — an out-of-bounds index
  traps against the slice's own length (`array index {i} out of bounds
  (len {n})`);
- the first `set`/`push`/`pop` on either side of a live share copies
  that side's window into a fresh block first, so the other side is
  unchanged;
- a slice grows and shrinks like any `[T]`: `w.push(9)` appends to the
  slice, `w.pop()` removes its last element;
- reslicing adds offsets on the same block (`w.slice(a, b)`), with no
  parent chain;
- parent growth leaves the slice alone: `v.push(5)` copies `v`'s window
  out first when the block is shared;
- a reference-element slice retains its window's elements (no copy); the
  elements are shared handles, so writes through a reference element hit
  the shared cell.

`bytes` rides the same law and has no write path, so `b.slice(from, to)`
shares its block and never copies.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let v: [int32] = [1, 2, 3, 4];
    let w = v.slice(1, 3);         // [2, 3] — shares v's block
    w[0] = 20;                     // copies w's window; v is unchanged
    w.push(9);                     // [20, 3, 9]
    v.push(5);                     // v copies once, then grows
    let v2 = v[0]; let v3 = v[1]; let v4 = v[2]; let v5 = v[3]; let v6 = v[4]; let v7 = w[0]; let v8 = w[1]; let v9 = w[2]; log.info(f"[{v2} {v3} {v4} {v5} {v6}] [{v7} {v8} {v9}]");
}
```

```text
[1 2 3 4 5] [20 3 9]
```
