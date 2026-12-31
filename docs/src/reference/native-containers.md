# Native containers API surface

A "native container" is host state rut can hold: a provider-owned resource
addressed by an `opaque` handle, with a set of **host rows** as its API
and a **wrapper struct** on the rut side. No second struct system, no
per-instantiation machinery: the declaration is host rows with concrete
signatures over `opaque` ([host functions](host-fns.md)), the
implementation is a package-local provider artifact ([providers](providers.md)), and the wrapper is ordinary rut source the compiler can
optimize around.

## The pattern

Declaration — rut source, ships with the package:

```rut
// my_map/src/index.rut
export host function my_map_new(cap: int32) -> opaque;
export host function my_map_set(m: opaque, k: string, v: opaque) -> nil;
export host function my_map_get(m: opaque, k: string) -> ?opaque;
export host function my_map_size(m: opaque) -> int32;
```

Manifest — declares the provider artifacts implementing the rows:

```jsonc
// my_map/rut.jsonc
{
  "name": "my_map",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/my_map.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:clocks", "wasi:random"] },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/my_map.web.wasm", "abi": 1 }
    ]
  }
}
```

The portable default is the WASI 0.3 component (`kind: "wasi"`, target
`wasm32-wasip3`, artifact `host/wasi/wasm32-wasip3/…`, catalog v2
`imports`), built for the component lane; `web-wasm` is the browser
exception. Both implement the same rows.

Implementation — a `rut-provider` crate (kept at `my_map/provider/` or
`pkgs/my_map/host/` for repo packages; see [providers](providers.md)):

```rust
use rut_provider::{
    async_row, opaque, provider, sync_row, Opaque, RowOutcome, RutStringHandle, Trap, TrapKind,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

fn stores() -> &'static Mutex<HashMap<u32, HashMap<String, Opaque>>> {
    static STORES: OnceLock<Mutex<HashMap<u32, HashMap<String, Opaque>>>> = OnceLock::new();
    STORES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn my_map_new(cap: i32) -> RowOutcome<Opaque> {
    let handle = opaque();                      // provider-local u32, 0 = null
    stores().lock().unwrap().insert(handle.local(), HashMap::new());
    let _ = cap;                                 // capacity is advisory
    RowOutcome::Ok(handle)
}

fn my_map_set(m: Opaque, k: RutStringHandle, v: Opaque) -> RowOutcome<()> {
    let mut t = stores().lock().unwrap();
    let Some(map) = t.get_mut(&m.local()) else {
        return RowOutcome::Failed(Trap::new(TrapKind::Invalid, "unknown map"));
    };
    map.insert(k.to_string(), v); // explicit owned copy for stored host state
    RowOutcome::Ok(())
}

fn my_map_get(m: Opaque, k: RutStringHandle) -> RowOutcome<Option<Opaque>> {
    let t = stores().lock().unwrap();
    let got = t.get(&m.local()).and_then(|map| map.get(k.as_str()).copied());
    RowOutcome::Ok(got)
}

fn my_map_size(m: Opaque) -> RowOutcome<i32> {
    let t = stores().lock().unwrap();
    RowOutcome::Ok(t.get(&m.local()).map_or(0, |map| map.len() as i32))
}

provider!(package = "my_map", rows = [
    sync_row!(module = "index.rut", my_map_new: (int32) -> opaque),
    sync_row!(module = "index.rut", my_map_set: (opaque, string, opaque) -> ()),
    sync_row!(module = "index.rut", my_map_get: (opaque, string) -> ?opaque),
    sync_row!(module = "index.rut", my_map_size: (opaque) -> int32),
]);
```

`RowOutcome::Ok(None)` encodes a null/absent `?opaque` answer; map
values cross as opaque handles (provider-local on the wire, translated
by the host driver into global `HostOpaque` identities). The descriptor's
row hashes are computed from the package name + module path + leaf +
wire shapes, so the loader binds them to the package's exact `Spec`.

Consumer side — an ordinary rut struct; every method is exactly one host
call:

```rut
import { my_map_new, my_map_set, my_map_get, my_map_size } from "my_map";

export struct MyMap {
    h: opaque;

    public function new(cap: int32) -> Self { return Self { h: my_map_new(cap) }; }
    public function set(self, k: string, v: opaque) -> nil { my_map_set(self.h, k, v); }
    public function get(self, k: string) -> ?opaque { return my_map_get(self.h, k); }
    public function size(self) -> int32 { return my_map_size(self.h); }
}
```

Consumers recover values with `opaque::downcast::<V>(box)` — `nil` on
mismatch, checked, never a trap ([opaque](opaque.md)).

## The connection contract — three check lanes

| check lane | when | checks | errors to |
|---|---|---|---|
| **compile** | compile | every call vs the declared host rows: concrete shapes over the crossing set. Checking needs no Rust/provider. | rut author |
| **descriptor/row binding** | engine build / boot | provider descriptor package name + rows match the compiled demands for the exact `Spec` one-for-one (hash, type_params, shapes, is_async); package manifest/channel/target/abi/imports valid | loader / host developer |
| **provider validation** | engine build / boot | artifact sha256 vs record; `web-wasm` core features/start/memory max/exports/memory/imports or `wasi` component features/`rut:provider/api` exports/declared+granted WASI imports pass `rut-wasmcheck` | host developer / operator |

Any mismatch fails boot before a provider body runs. There is no
re-entrant call from a provider into the guest and no engine handle in
the provider signature.

## What crosses

The crossing rule is the whole story ([value boundary](value-boundary.md)):
primitives, `string`, `bytes`, `[T]`, `map<K, V>`, `opaque`, tuples of those,
and `?T` over any crossing element. In-row `string` arrives as a
`RutStringHandle` over the provider-local args backing (`k.as_str()` borrows,
`k.to_string()` is the explicit owned copy). A host map's **values** cross
as `opaque` — `set` stores the handle unopened, `get` hands it back. The
host translates provider-local handles to global `OpaqueTable` handles
with dedupe/refcount; the last guest drop queues a provider `opaque_drop`
release at the boundary.

## The bounded host token

There is no `Box<dyn Any>` Rust payload inside the guest any more. The
provider owns its resources behind its local handle table; the host's
`HostOpaque` is a global-table token with a generation fence:

| concept | meaning |
|---|---|
| `HostOpaque` (rut-host) | handle token for a host/provided opaque; clone retains; last drop queues a release |
| `OpaqueTable` (rut-host) | global refcount/local-mapping table; generation bumps on reset; stale drops are no-ops, stale token use is `Err(Trap)` |
| provider local `Opaque(u32)` | provider-owned handle (0 = null); dropped through `rut_host_opaque_drop_v1` (the `web-wasm` core lane) or the component `opaque-drop` WIT export |
| `opaque(nil)` / null handle | encodable value; routes as provider null handle 0 and round-trips to `opaque(nil)` |
| non-nil rut erasure box without provider handle | crossing a provider row faults `Invalid` |

## Notes

- **Hashing**: the guest's `map<K, V>` hashes `string` keys by content;
  key admission and hashing are the guest/runtime's own — no user
  hashing contract crosses the boundary. Map keys crossing the boundary
  are limited to the admitted set (integer primitives, `boolean`, `string`,
  `bytes`).
- **Containers cross as snapshots**: `[T]` and `map<K, V>` cross as
  `RutArrayHandle<T>` / `RutMapHandle<K, V>` shared handles over
  receiver-side backing (`iter`/`get`/`slice` share it; `to_vec()` is the
  explicit owned flattening). They are read-only snapshots, never live
  aliases; per-element mutable host state still crosses as `opaque`.
- **Builtin answers flow back natively**: a provider row may answer an
  optional crossing value; the guest cannot tell it was not written in
  rut.
- **Memory**: provider resources are released by provider `opaque_drop`
  when the global refcount reaches zero (queued/flushed at engine
  boundaries), and by the `rut_host_reset_v1` final sweep on reset on the
  core lane (a WASI component cancels/drops and recreates its instance) —
  no collector involvement ([the Rc heap](rc-heap.md)).
- **Provider async rows**: `async_row!` in the same declaration — on the
  `wasm32-wasip3` component lane an `async fn` handler returning
  `RowOutcome<T>`; on the core lane (`web-wasm`) the `AsyncPoll<T>`
  state-machine form; the host future bridge handles the type fact
  ([host futures](host-futures.md)).

## In-tree consumers

- **`ink`** — `Logger` wrapper struct over `create_logger`/`logger_log`
  rows implemented by its `wasi` (WASI 0.3 component, `wasi:cli`) and
  `web-wasm` (browser console) providers ([builtin and the
  packages](packages.md)).
- **`http`** — `HttpClient`/`Response`/`ByteStream` wrappers over
  `net/` + `stream/` rows implemented by its `wasi` (`wasi:http`
  outgoing handler) and `web-wasm` (browser fetch) providers.
- **`json`** — pure rut over the guest's builtin `[T]`/primitive `map`
  with no host calls: its reflection walker (`encode_json` /
  `decode_json` / `decode_json_bytes`, plus `write_json` / `read_json`
  over `JsonWriter` / `JsonReader`) and `OverriddenJsonCodec` compose
  directly on the guest containers.
- **keyed collections are primitives, not host state** — `map<K, V>`
  lives in the runtime/guest in unordered hash-table order (a `for..of`
  loop takes a snapshot at loop start; no insertion order is promised);
  a set is `map<K, nil>`
  ([primitive types](primitive-types.md#keyed-tables--mapk-v)).
