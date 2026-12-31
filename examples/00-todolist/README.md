# 00-todolist — a Rust app that embeds rut

The smallest **runnable** host example: all the examples in this
directory run end to end today, and this is the shortest walk through
the embed loop.

The split:

| file | role |
|---|---|
| `src/index.rut` | **the rut part** — `TodoList` struct with full CRUD (`add` / `len` / `title_of` / `render` / `set_done` / `remove`) plus the `offer function demo() -> string` the host calls. No `main` — it's a library |
| `src/main.rs` | **the Rust part** — the embedder: pack the directory, compile it to one guest core-wasm module + metadata, convert to `EngineInput`, build the native wasmtime engine, call `demo` |
| `tests/session.rs` | asserts the whole CRUD run and a wrong-shape trap; runs with `cargo nextest run -p todolist` |

## Run it

```sh
cargo run -p todolist            # from the repo root
```

Output (abridged):

```
TodoList[2]
  #2 [x] implement the VM
  #3 [ ] ship the demo
fuel used: <checkpoints> of 1000000
```

## The design

**The host owns the run; rut owns the data.**

1. The embedder packs the module directory with the one packer over the
   two seams (`Packer::builder(&fs, &depot)`), parses the source zip back
   into a `rut_driver::Bundle`, and compiles through
   `Session::builder().bundle(program).build().compile()`.
2. `compiled.into_engine_input()` maps the compiler artifact
   (`Emitted`) into the engine-neutral `EngineInput`; the native
   `rut_wasmtime::Engine::builder(input)` pairs it with
   `ProviderPolicy::new()` and explicit `Limits` (`fuel`,
   `cancel_fuel`, `heap_limit_bytes`).
3. `engine.call_offer("demo", ())` crosses plain values only —
   `string`/`int32`/`boolean` — no `opaque` handle and no `TodoList` instance
   ever leaves the guest. The `offer function` surface is checked
   against the crossing rule at compile time.

## What it demonstrates

- **`offer function`** — the host-callable surface ([loading and the
  embed loop](../../docs/src/reference/loading.md)), distinct from
  `export` / `public` (rut visibility, [modules and
  visibility](../../docs/src/reference/modules-and-visibility.md) — no
  type limits there). A `TodoList` parameter on an offer function is a
  source diagnostic, never a call-time failure.
- **module shape** — offer functions are compilation roots, so a library
  module with no `main` still emits every offer function.
- **source-only pipeline** — no compiled artifact is stored or fetched;
  the module directory is packed, parsed, and compiled in-process.
- **budgets** ([resource limits and fuel](../../docs/src/reference/resource-limits.md)) —
  the run executes under fuel + heap limits; embedder mistakes (wrong
  value shape) come back as named traps, never silent zeros.
- the executable surface — structs (`Self {}` construction, zero-param
  `new`), structs with field initializers, `[T]`/`?T` optionals,
  `if/else`, `&&`/`||`, `when` with block arms, f-strings,
  `opaque(v)`/`opaque::downcast::<T>` inside the package.
