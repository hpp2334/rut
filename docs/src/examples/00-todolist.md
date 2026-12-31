# 00 — Todolist

The first runnable host example, and the template for the rest of the
chapter: a Rust program embeds rut, compiles a rut **library** (there is
no `main` in it), and drives the library through its `offer function`
surface. The split is two sides — `src/index.rut` (the rut module) owns
the data and the logic as a `TodoList` struct with full CRUD;
`src/main.rs` owns the run: pack the directory, compile, convert to
`EngineInput`, build the wasmtime engine under policy/limits, call the
offer. The one-sentence design rule: **the host owns the run, rut owns
the data.**

## Run it

```sh
cargo run -p todolist        # from the repo root
cargo test -p todolist       # the same run asserted as a test
```

The run prints the rendered two-item list and the fuel telemetry:

```text
TodoList[2]
  #2 [x] implement the VM
  #3 [ ] ship the demo
fuel used: 978 of 1000000
```

(The instruction labels in the demo data are just strings in this
repository's history; the example's rut code runs in the core-wasm
engine.)

## Code tour

### The data: a struct with fields and methods in one body

`examples/00-todolist/src/index.rut` — the type body declares fields
first, then its methods ([Structs and records](../reference/structs.md)).
Unannotated members are module-private. The block below is the struct
verbatim — `new`, `add`, and `remove` — closed with a `main` so it runs on
its own; the example file itself has no `main` — it is a library the host
drives through its `offer function` surface:

```rut
import { Logger } from "ink";

struct Todo {
    id: int32;
    title: string;
    done: boolean = false;      // field initializer — `done` may be omitted
}

export struct TodoList {
    items: [Todo];            // unannotated members = module-private
    next_id: int32;

    public function new() -> Self {
        return Self { items: [], next_id: 1 };
    }

    // ---- CREATE ----

    public function add(self, title: string) -> int32 {
        let id = self.next_id;
        self.items.push(Todo { id: id, title: title });
        self.next_id += 1;
        return id;
    }

    // ---- DELETE ----

    public function remove(self, id: int32) -> boolean {
        let kept: [Todo] = [];
        let removed = false;
        for (let t of self.items) {
            when (t.id == id) {
                true -> { removed = true; },   // drop the row
                else -> { kept.push(t); },     // keep everything else
            }
        }
        if (removed) {
            self.items = kept;
        }
        return removed;
    }
}

offer function main() {
    let log = Logger::new("todos");
    let list = TodoList::new();
    list.add("implement the VM");
    list.add("ship the demo");
    let first = list.remove(1);
    let second = list.remove(1);
    let v = list.items.length(); log.info(f"remove(#1) = {first}, again = {second}, left: {v}");
}
```

```text
remove(#1) = true, again = false, left: 1
```

Note `self`: writing through a struct handle needs no header spelling —
mutation is the default, the same law [01 — Sort](01-sort.md)
exercises on plain arrays — `add` and `remove` both write through it.
`remove` filters through a `when`: the matching row is dropped,
everything else is kept, and the list is rewritten only if something was
actually removed. The read side (not shown) is ordinary code — `len`,
`title_of` (which returns `""` for a miss; the example pairs it with
`has_title` because there is no `?.` sugar), and a `render` built from
f-strings.

### The host surface: one offer over plain values

The example's offer surface is one self-contained `demo() -> string`
function that runs the CRUD session and returns the rendered listing:

```rut
offer function demo() -> string {
    let list = TodoList::new();
    let rfc = list.add("write the RFC");
    let vmf = list.add("implement the VM");
    let _demo = list.add("ship the demo");
    list.set_done(vmf, true);
    list.remove(rfc);
    return list.render();
}
```

Only plain values cross: primitives, `string`, `bytes`, `[T]`, `map<K, V>`,
tuples/optionals of those, and host-owned `opaque` handles (`string`/`bytes`/
`[T]`/`map<K, V>` arrive as shared `Rut*Handle` snapshots). A language erasure box minted by
`opaque(v)` stays package-internal — it is not a provider handle and
faults `Invalid` if it reaches a host crossing ([value boundary](../reference/value-boundary.md)); the example therefore never returns one.
`offer function` marks the host-callable surface — distinct from
`export`, which is use-visibility for other rut modules and carries no
crossing limits ([Modules and visibility](../reference/modules-and-visibility.md)). Erasure is the
`opaque(v)` type-call and recovery is `opaque::downcast::<T>(o) -> ?T` — a
wrong box answers `nil`, never a trap ([opaque — erasure and
downcast](../reference/opaque.md)). Internal helpers are ordinary
`function`s and may speak in full types.

### The embedder: source-only pipeline, wasmtime, budgets

`examples/00-todolist/src/main.rs` packs the directory over the two
seams, compiles, checks diagnostics, converts to `EngineInput`, builds
the native engine with `ProviderPolicy::new()` and explicit limits, and
calls `demo`:

```rust
fn load(base: &Path) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let root = rut_native::resolve_cwd(base)
        .map_err(|e| rut_driver::RunError::law(format!("cannot resolve {}: {e}", base.display())))?;
    let home = rut_native::rut_home_key()
        .map_err(|e| rut_driver::RunError::law(format!("cannot resolve the rut home: {e}")))?;
    let mut depot_fs = rut_native::Disk::new();
    let depot = rut_driver::FileDepot::at(&mut depot_fs, &home);
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .map_err(|e| rut_driver::RunError::law(e.to_string()))?;
    rut_driver::Bundle::parse(packed.bytes())
}

let compiled = rut_driver::Session::builder()
    .bundle(program)
    .build()
    .compile()
    .expect("compile the module dir");
assert!(compiled.diags().is_empty());
let limits = rut_host::Limits {
    fuel: 1_000_000,
    cancel_fuel: 1_000_000,
    heap_limit_bytes: Some(4 * 1024 * 1024),
};
let mut engine = rut_wasmtime::Engine::builder(compiled.into_engine_input().expect("input"))
    .provider_policy(rut_host::ProviderPolicy::new())
    .limits(limits)
    .build()
    .expect("build engine");
let rendered: rut_host::RutStringHandle = engine.call_offer("demo", ()).expect("demo");
println!("{}", rendered.as_str()); // borrow; rendered.to_string() is the explicit copy
println!("fuel used: {} of 1000000", engine.fuel_used());
```

The run executes under explicit budgets — fuel is a coarse checkpoint
budget (function-entry/loop ticks plus runtime loop checkpoints), the
heap cap is a byte limit enforced by the runtime allocator — so a
runaway module fails loudly instead of hanging the host
([Resource limits and fuel](../reference/resource-limits.md)). The
tests also assert that a wrong-shaped argument traps cleanly.

## Takeaways

- `offer function` is the host-callable surface; its signatures are checked
  against the crossing rule at compile time, so a bad plan is a
  diagnostic, never a call-time surprise.
- State lives rut-side; plain values cross and instances never do.
- Erasure is `opaque(v)`; recovery is `opaque::downcast::<T> -> ?T`.
- Budgets (fuel + heap) are the embedder's call, and every embedder
  mistake comes back as a named trap.
- The same file works as a library: offer functions are compilation roots, so
  a module with no `main` still emits every offer function.

Next: [01 — Sort](01-sort.md) scales the pattern to five algorithms
and shows what recursion costs in fuel. The crossing rules behind this
page are in [the host boundary](../core-concepts/host-boundary.md).
