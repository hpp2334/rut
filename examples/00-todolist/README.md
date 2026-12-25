# 00-todolist — a Rust app that embeds rut

The smallest **runnable** host example: six of the seven `examples/`
projects run end to end today (`04-custom-async` is the parse-only
corpus), and this one is the shortest walk through the embed loop.

The split:

| file | role |
|---|---|
| `src/index.rut` | **the rut part** — `TodoList` struct with full CRUD (`add` / `len` / `title_of` / `render` / `set_done` / `remove`) + the `offer function` surface the host calls. No `main` — it's a library |
| `src/main.rs` | **the Rust part** — the embedder: compile → verify → drive the run through `vm.call` |
| `tests/session.rs` | asserts the whole CRUD run; runs under `cargo test --workspace` |

## Run it

```sh
cargo run -p todolist            # from the repo root
```

Output (abridged):

```
added: #1, #2, #3
set_done(#2, true)
title_of(#2) = "implement the VM"
title_of(42) = ""
remove(#1) = true
remove(#1) again = false
TodoList[2]
  #2 [x] implement the VM
  #3 [ ] ship the demo
second list #1: 0 todos
fuel used: 978 of Some(1000000)
```

## The design

**The host owns the run; rut owns the data.**

1. `create_container()` → `opaque` — rut boxes a fresh container and the
   host holds the handle (`Value::Opaque`, the Rust-side handle —
   internal names keep theirs). `opaque` is the one cell an
   embedder may keep ([opaque](../../docs/src/reference/opaque.md)).
2. `create(container)` → `u32` — a new list inside the container; the
   host keeps the handle and passes it (plus the container) to every
   later call.
3. CRUD calls cross with **plain values only**: `str`/`i32`/`bool` in,
   `u32`/`i32`/`bool`/`str` out (the
   [value boundary](../../docs/src/reference/value-boundary.md)) —
   plus the `opaque` container handle itself. `TodoList`
   instances never leave the VM.

## What it demonstrates

- **`offer function`** — the host-callable surface ([loading](../../docs/src/reference/loading.md)),
  distinct from
  `public` (rut member visibility,
  [modules and visibility](../../docs/src/reference/modules-and-visibility.md) — no type
  limits there). An offer's signature is checked against the crossing
  rule **at compile time**: a `TodoList` parameter on an offer function is a
  source diagnostic, never a call-time failure.
- **module shape** — offer functions are compilation roots, so a library module
  with no offer function still emits every offer function it declares (`offer function main`
  stays the ordinary script name)
- **budgets** ([resource limits](../../docs/src/reference/resource-limits.md)) — the
  run executes under fuel + heap limits;
  embedder mistakes (wrong value shape) come back as named traps, never
  silent zeros
- the executable surface — structs (`Self {}` construction,
  zero-param `new`, `-> Self`), structs with field initializers,
  `[T]`/`?T` optionals, `if/else`, `&&`/`||`, `when` with
  block arms, f-strings, `opaque(v)`/`opaque::downcast<T>`
