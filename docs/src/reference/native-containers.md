# Native containers API surface

A "native container" is host state rut can hold: a Rust value boxed as an
`opaque` handle, with a set of **host functions** as its API and a **wrapper
struct** on the rut side. No second struct system, no per-instantiation
machinery: the declaration is host functions with concrete signatures over
`opaque` ([host functions](host-fns.md)), and the wrapper
is ordinary rut source the compiler can optimize around.

## The pattern

Declaration — rut source, ships with the plugin:

```rut
// my_map/src/index.rut
export host function my_map_new(cap: i32) -> opaque;
export host function my_map_set(m: opaque, k: str, v: opaque) -> nil;
export host function my_map_get(m: opaque, k: str) -> ?opaque;
export host function my_map_size(m: opaque) -> i32;
```

Implementation — Rust bodies only; values stay sealed boxes:

```rust
use rut_vm::interp::Vm;
use rut_vm::{HostPkg, Opaque, OpaqueRef, Trap};
use std::collections::HashMap;

struct MyMap { inner: HashMap<String, OpaqueRef> }

pub fn my_map_pkg() -> HostPkg {
    let mut pkg = HostPkg::new("my_map");
    rut_vm::pkg_fn!(pkg, ("index.rut", "my_map_new"), (i32,) -> OpaqueRef,
        |vm: &mut Vm, cap: i32| {
            Ok(Opaque::alloc(vm, MyMap::with_capacity(cap.max(0) as usize))?
                .handle().clone())
        });
    rut_vm::pkg_fn!(pkg, ("index.rut", "my_map_set"), (OpaqueRef, &str, OpaqueRef) -> (),
        |vm: &mut Vm, m: OpaqueRef, k: &str, v: OpaqueRef| {
            let map = Opaque::<MyMap>::from_handle(&m)?;
            map.with_mut(vm, |_vm, map| {         // exclusive, call-scoped
                if let Some(old) = map.inner.insert(k.to_string(), v) {
                    drop(old);                    // releases the displaced box
                }
                Ok(())
            })
        });
    rut_vm::pkg_fn!(pkg, ("index.rut", "my_map_get"), (OpaqueRef, &str) -> Option<OpaqueRef>,
        |vm: &mut Vm, m: OpaqueRef, k: &str| {
            let map = Opaque::<MyMap>::from_handle(&m)?;
            Ok(map.with(|map| map.inner.get(k).cloned())?) // Option<OpaqueRef>
        });
    rut_vm::pkg_fn!(pkg, ("index.rut", "my_map_size"), (OpaqueRef,) -> i32,
        |_vm, m: OpaqueRef| {
            let map = Opaque::<MyMap>::from_handle(&m)?;
            Ok(map.with(|map| map.inner.len() as i32)?)
        });
    pkg.build()
}
// the built pkg rides the chain: Session::builder().bundle(program).host(my_map_pkg())
```

The locator is the structured `(module_path, leaf)` pair — `"index.rut"`
for rows in the package root, `"net/index.rut"` for rows under `net/`.
The driver resolves it against the mounted package's `Spec` and
`ModuleTree` and derives the compiler `HostKey`; the linked row carries
only its dense `HostBindingId`, display label and signature.

Consumer side — an ordinary rut struct; every method is exactly one host
call:

```rut
import { my_map_new, my_map_set, my_map_get, my_map_size } from "my_map";

export struct MyMap {
    h: opaque;


    public function new(cap: i32) -> Self { return Self { h: my_map_new(cap) }; }
    public function set(self, k: str, v: opaque) -> nil { my_map_set(self.h, k, v); }
    public function get(self, k: str) -> ?opaque { return my_map_get(self.h, k); }
    public function size(self) -> i32 { return my_map_size(self.h); }
}

```

Consumers recover values with `opaque::downcast<V>(box)` — `nil` on
mismatch, checked, never a trap ([opaque](opaque.md)).

## The connection contract — two check lanes

| check lane | when | checks | errors to |
|---|---|---|---|
| **compile/verify** | compile / verify | every call vs the declared host rows: concrete types over the crossing set. Checking needs **no Rust**. | rut author |
| **boot join** | boot | every `Func::Host` row in the linked program has a bound, signature-equal implementation under its dense `HostBindingId` — a pure data compare ([host functions](host-fns.md)). | loader / embedder |

A binding id bound that no decl declares is an embedder startup error
(typo guard). Drift between the halves never reaches a rut runtime.

## What crosses

The crossing rule is the whole story ([value boundary](value-boundary.md)):
primitives, `str` (hashed host-side by **content**), `bytes`, tuples and
`?T` over those, and `opaque`. A host map's **values** cross as
`opaque` — `set` stores the box unopened, `get` hands it back. Nothing native re-enters the
VM through a vtable, and no native signature has a type parameter.

## The typed box view

| API | Meaning |
|---|---|
| `Opaque::alloc(vm, val)` | mint a box; shallow `size_of::<T>()` charged to the heap budget |
| `Opaque::alloc_hosted(vm, val)` | opt the payload into a `finalize(heap)` release hook |
| `Opaque::from_handle(&h)` | the checked view; a wrong payload `T` traps naming both sides |
| `o.with(\|v\| …)` | shared borrow; nested `with`s stack |
| `o.with_mut(vm, \|vm, v\| …)` | exclusive borrow; a re-entrant call touching the same box traps `borrowed by an outer host call` |
| `o.handle()` | the erased `OpaqueRef` to hand back to rut |

Guards live on the store entry and clear on return; to keep data, copy
([value boundary](value-boundary.md)).

## Notes

- **Hashing**: the VM's `map<K, V>` hashes `str` keys by content; key
  admission and hashing are the engine's own — no user hashing contract
  crosses the boundary.
- **Containers do not cross**: `[T]` stays inside the VM. Iterate via
  per-element functions, keep the index rut-side, or pack into `bytes`.
- **Builtin answers flow back natively**: a function may return an optional
  built host-side (any `?T` over a crossing element — `?str`,
  `?bytes`, `?opaque`, `?i32`, `?(i32, str)`, …); rut cannot tell it
  was not written in rut.
- **Memory**: the instance lives in the box; at rc-0 the payload's
  `finalize` hook runs first, then Rust `Drop` — dropping the container
  releases every stored handle deterministically, with no collector
  involvement ([the Rc heap](rc-heap.md)). An `OpaqueRef`'s own `Drop`
  releases its reference; dropping a stored handle is the release.

## In-tree consumers

- **the logger** — `ink`'s two host rows behind the `Logger` wrapper
  struct ([builtin and the packages](packages.md)).
- **keyed collections are primitives, not host state** —
  `map<K, V>` lives in the VM (the table, its hash words, and the key
  admission law are the engine's own), so there is no host package, no
  crossing, and no `opaque` key/value box. A set is `map<K, nil>`
  ([primitive types](primitive-types.md#keyed-tables--mapk-v)).
- **`json`**'s container wrappers are json's own rut source over the
  same packages ([builtin and the packages](packages.md)).
