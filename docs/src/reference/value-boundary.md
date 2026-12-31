# Value boundary and handles

The one place tagged values exist: the host boundary. Inside the guest,
values are runtime cells with statically known layouts
([reified types](../core-concepts/reified-types.md)); crossing into Rust
materializes checked `HostValue`s, opaque host tokens, and shared
receiver-side handles for the reference types. The currency of the
boundary is the pinned concrete types in `rut-host`: **`HostValue`,
`HostOpaque`, `RutStringHandle`, `RutBytesHandle`, `RutArrayHandle`,
`RutMapHandle`, `HostArgs`, `HostRet`, `HostShape`, `Trap`** — plus the
normalized packet wire from `rut-abi` for engine calls and external
providers (component providers carry the same value codec inside a WIT
`list<u8>` envelope/`outcome` record). `rut_host::rust` rows are invoked
directly with `HostValue`/`HostOpaque`/handles (no provider packet wire
spoken to the Rust handler). The internal runtime heap format stays out of
it: nothing exposes a guest cell handle, no pointer or allocation is
shared across a hop, and there are no re-entrant calls across the
boundary. Handles are read-only receiver-side snapshots; converting to
owned Rust data is explicit.

## The crossing set

What may cross is a **compile-time property of the surface**. A violation
is a compile error on the declaration or provider row — never a call-time
failure.

- **Parameters and returns** cross over: the primitives (`int8`–`int64`,
  `uint8`–`uint64`, `float32`, `float64`, `boolean`), `string`, `bytes`, `opaque`, `[T]`
  where `T` crosses, `map<K, V>` where `K` is an admitted map key
  (integer primitives, `boolean`, `string`, `bytes`) and `V` crosses, and `?T`
  over any of those, one level deep.
- Tuples cross field-by-field (1..=8 elements); each field must itself
  cross. The whole shape is at most 16 nodes.
- Offer functions follow the same rule in both directions: `?T` crosses iff
  `T` crosses.
- Everything else — structs, interface-typed values, closures, futures —
  stays inside the guest. Seal polymorphic values in the erasure box:
  `opaque(v)` at the call, `opaque::downcast::<T>(v)` after
  ([opaque — erasure and downcast](opaque.md)).

## The shared handles

`string`, `bytes`, `[T]`, and `map<K, V>` cross as owned shared handles with
`Rc` semantics — not borrowed Rust references and not owned `String` /
`Vec<u8>` / `Vec<T>` / `HashMap`. The one home is `rut-abi::refs`
(compiled only with the non-default `alloc` feature; `rut-host` and
`rut-provider` enable it and re-export the four types at their crate
roots).

```rust
// rut-abi::refs — all Clone (O(1) shared-handle clone), receiver-side backing
pub struct RutStringHandle { /* Rc-backed byte buffer + valid-UTF-8 range */ }
pub struct RutBytesHandle { /* Rc-backed byte buffer + range */ }
pub struct RutArrayHandle<T> { /* Rc-backed element range */ }
pub struct RutMapHandle<K, V> { /* Rc-backed entry range */ }

impl RutStringHandle {
    pub fn from_bytes(rb: RutBytesHandle) -> Result<RutStringHandle, RutHandleError>; // validates UTF-8, no copy
    pub fn len(&self) -> usize;             // codepoints (matches rut string.length)
    pub fn byte_len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn as_str(&self) -> &str;           // borrow of receiver-side backing, no copy
    pub fn slice(&self, from: usize, to: usize) -> RutStringHandle; // codepoint indices, same backing
    pub fn to_string(&self) -> String;      // explicit copy — the ONLY owned String exit
}
impl From<&str> for RutStringHandle { /* copies into a fresh receiver-side buffer */ }
impl From<String> for RutStringHandle { /* moves into backing */ }

impl RutBytesHandle {
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn as_slice(&self) -> &[u8];
    pub fn get(&self, index: usize) -> Option<u8>;
    pub fn slice(&self, from: usize, to: usize) -> RutBytesHandle; // byte offsets, same backing
    pub fn to_vec(&self) -> Vec<u8>;        // explicit copy — the ONLY owned Vec<u8> exit
}
impl From<&[u8]> for RutBytesHandle { /* copies into a fresh receiver-side buffer */ }
impl From<Vec<u8>> for RutBytesHandle { /* moves into backing */ }

impl<T: Clone> RutArrayHandle<T> {
    pub fn from_vec(Vec<T>) -> RutArrayHandle<T>; // explicit construction by the producer
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn get(&self, index: usize) -> Option<T>;
    pub fn slice(&self, from: usize, to: usize) -> RutArrayHandle<T>;
    pub fn iter(&self) -> impl Iterator<Item = T> + '_;
    pub fn to_vec(&self) -> Vec<T>;         // explicit owned flattening
}

impl<K: PartialEq, V: Clone> RutMapHandle<K, V> {
    pub fn from_entries(Vec<(K, V)>) -> RutMapHandle<K, V>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn get(&self, key: &K) -> Option<V>;
    pub fn contains_key(&self, key: &K) -> bool;
    pub fn iter(&self) -> impl Iterator<Item = (K, V)> + '_;
    pub fn to_vec(&self) -> Vec<(K, V)>;    // explicit owned flattening
}
```

Rules on the handles:

- Cheap `Clone` (shared handle); methods returning slices/sub-containers
  (`slice`) share the same backing storage and copy no bytes/elements.
- `as_str`/`as_slice` borrow the receiver-local backing; they expose no
  pointer into another side.
- `to_string`/`to_vec` are the explicit owned exits. `RutStringHandle::slice`
  follows rut `string.slice` codepoint semantics and panics on out-of-range
  bounds (a provider row panic is contained to `TrapKind::Panic`);
  `RutBytesHandle::slice` / `RutArrayHandle::slice` use byte/element
  indices.
- `RutMapHandle` keys are limited to the language's map-key set: integer
  primitives, `boolean`, `RutStringHandle`, `RutBytesHandle` (the same admission
  as `Types::map_key_ok`).
- The handles are `Rc`-backed, single-thread (`!Send`/`!Sync`): handles
  live and die on the thread that owns their backing, matching the
  single-threaded guest model. A host that wants OS threads copies to
  owned data explicitly first.
- The handles are read-only views of the receiver-side snapshot; crossing
  never aliases the owner's live allocation. Mutating a guest array/map
  after it has crossed is not observed by an already-received handle, and
  mutating a handle's `to_vec()` result does not affect the owner. No
  `Vec`/`HashMap` is returned by any accessor other than the explicit
  `to_vec`.

## The concrete boundary types

```rust
pub enum HostValue {
    Nil,
    Boolean(bool),
    Int8(i8), Int16(i16), Int32(i32), Int64(i64),
    Uint8(u8), Uint16(u16), Uint32(u32), Uint64(u64),
    Float32(f32), Float64(f64),
    String(RutStringHandle), Bytes(RutBytesHandle),
    Array(RutArrayHandle<HostValue>),
    Tuple(Vec<HostValue>),
    Map(RutMapHandle<HostValue, HostValue>),
    Option(Option<Box<HostValue>>),
    Opaque(HostOpaque),
}
pub struct HostOpaque { /* private: handle, generation, owner */ }
impl HostOpaque {
    pub fn new<T: Send + Sync + 'static>(value: T) -> HostOpaque;
    pub fn nil() -> HostOpaque;
    pub fn is_nil(&self) -> bool;
    pub fn downcast<T: Send + Sync + 'static>(&self) -> Result<Arc<T>, Trap>;
    pub fn handle(&self) -> Result<u32, Trap>;
}
pub struct TrapSite {
    pub module: String,
    pub span_start: u32, pub span_end: u32,
    pub line: u32, pub column: u32,
}
pub struct TrapFrame {
    pub module: String,
    pub line: u32, pub column: u32,
}
pub struct Trap {
    pub kind: rut_abi::TrapKind,
    pub message: String,
    pub site: Option<TrapSite>,
    pub frames: Vec<TrapFrame>,
    pub truncated: bool,
}
pub struct PolicyError(pub String);
pub struct FuelError(pub String);
pub trait HostArgs: Sized {
    fn into_host_values(self) -> Result<Vec<HostValue>, Trap>;
    fn from_host_values(values: Vec<HostValue>) -> Result<Self, Trap>;
}
pub trait HostRet: Sized {
    fn from_host_value(v: HostValue) -> Result<Self, Trap>;
    fn into_host_value(self) -> Result<HostValue, Trap>;
}
pub trait HostShape {
    fn host_shape() -> rut_abi::shape::Shape;
    fn host_param_shapes() -> Vec<rut_abi::shape::Shape>;
}
```

`HostArgs`/`HostRet` are implemented for `()`, `bool`, every integer/float
width, `RutStringHandle`, `RutBytesHandle`, `RutArrayHandle<T>`,
`RutMapHandle<K, V>`, `HostOpaque`, `Option<T>` for supported `T`,
`HostValue`, and tuples of arity 1..=8 of supported elements. The
impls exist for the handles only — `String`, `&str`, `Vec<u8>`, `Vec<T>`,
and `HashMap` are not boundary types. Conversions validate
ranges/UTF-8/shape/handles/present tags and return `Err(Trap)`.
`HostShape` is the public shape-derivation trait mirroring those types
(`()` yields `nil` and no parameter shapes; a tuple contributes one shape
per element; `Option<T>` yields `opt`; `RutStringHandle` yields `elem(TY_STRING)`;
`RutBytesHandle` yields `elem(TY_BYTES)`; `RutArrayHandle<T>` yields
`Shape::array(T::host_shape())`; `RutMapHandle<K, V>` yields
`Shape::map(K::host_shape(), V::host_shape())`; all four handles are
optionable); it is the one Rust-side derivation used by `rut_host::rust`
rows and descriptor hashing.

## In-process Rust provider rows

A `kind: "rust"` package's rows are registered as a `rut_host::rust::RustProvider`
value on the host engine builder. Its typed rows cross directly through
this boundary — no `rut-abi` provider wire call/result block and no
provider artifact:

- `RustProvider::new(package_name)` returns a builder;
  `.sync_row::<A, R, _>(module_path, leaf, f)` /
  `.sync_generic::<A, R, _>(module_path, leaf, type_params, f)` take
  `F: Fn(A) -> Result<R, Trap> + 'static`; `.async_row` / `.async_generic`
  take `F: Fn(A) -> Box<dyn RustFuture> + 'static`; `.build()` validates
  the rows and computes the shared `RowSpec`/`RowHash`/descriptor from
  `A`/`R`'s `HostShape` (`module_path` is the `src/`-relative file path,
  `type_params` prepends that many `TY_UINT32` parameter shapes, `R` is the
  inner answer shape, never `Future`, and an async answer is one crossing
  shape, never a tuple).
- `A` is `HostArgs + HostShape`; `R` is `HostRet + HostShape`. The driver
  decodes guest args straight to `Vec<HostValue>`/`A` and normalizes the
  result value/trap into the same internal normalized packet/token path
  used by the runtime adapter — `web-wasm` core-lane providers stay on
  the ABI v1 result-block/call/poll/cancel wire, and a `wasi` provider is
  a 0.3 component speaking the `rut:provider@1.0.0` WIT contract
  (`list<u8>` envelopes + `outcome { status, refs, payload }`).
- `RustFuture::poll(&mut self, wake: &RustWake) -> RustPoll` returns
  `Pending { wakeable }`, `Ready(Result<HostValue, Trap>)`, or
  `Cancelled`; `cancel(&mut self)` is the idempotent cancel barrier.
  `RustFuture` is `'static` (not `Send`): the future runs on the engine
  thread and may hold handles. `RustWake = Arc<dyn Fn() + Send + Sync>`
  stays thread-safe and never re-enters the guest; a `wakeable` pending
  record is `WakeSource::Rust` and the engine polls it on a later turn
  ([host futures](host-futures.md)). Handles never cross a thread: a host
  worker thread copies to owned data first and signals through the wake
  callback.
- Handler `Err(Trap)` becomes a normalized FAILED result; a handler or
  future panic is caught at the driver boundary and mapped to
  `TrapKind::Panic`. Opaque values cross as `HostValue::Opaque(HostOpaque)`
  payloads in the shared `OpaqueTable` (below).

## Rust ↔ rut type map

| Rust type (typed boundary) | rut type | direction | notes |
|---|---|---|---|
| `i8` `i16` `i32` `i64` | `int8` `int16` `int32` `int64` | both | exact width, little-endian on the wire |
| `u8` `u16` `u32` `u64` | `uint8` `uint16` `uint32` `uint64` | both | `uint64` is never narrowed through `int64` |
| `f32` `f64` `bool` | `float32` `float64` `boolean` | both | IEEE bits / 1 byte |
| `()` | `nil` | both | the zero payload |
| `RutStringHandle` | `string` | both | shared handle over receiver-side UTF-8 backing; explicit `.to_string()` for owned `String`; wire encoding `len:u32 + UTF-8 bytes` |
| `RutBytesHandle` | `bytes` | both | shared handle over receiver-side octets; explicit `.to_vec()`; wire encoding `len:u32 + octets` |
| `RutArrayHandle<T>` | `[T]` | both | shared handle over receiver-side elements; `T` must cross; explicit `.to_vec()`; wire encoding `len:u32 + elements` |
| `RutMapHandle<K, V>` | `map<K, V>` | both | shared handle over receiver-side entries; `K` is an admitted key (integer primitives, `boolean`, `string`, `bytes`) and `V` crosses; explicit `.to_vec()`; wire encoding `len:u32 + (key, value)*` |
| `HostOpaque` | `opaque` | both | the global handle token; its table refcount transfers/retains |
| `Option<T>` | `?T` | both | wire encoding `present:u8 (0=None,1=Some) + payload` |
| `(A, B, …)` up to 8 | tuple | both | field-by-field under the tuple's field shapes |
| `HostValue` | whatever's declared | both | generic decode/encode over the same handles |

Nil-flattening is gone in the new boundary: optional payloads carry an
explicit `present` tag byte, so `Option<Option<T>>` is representable on
the wire and a present nil is distinct from absence. Typed conversions
still check shapes strictly.

## The wire: normalized packets

`rut-abi::packet` is the one format:

```text
PacketHeader {
  magic: u32, version: u32 = 1,
  status: u32,                 // RutPacketStatus: OK=0 / FAILED=1 / CANCELLED=2
  payload_len: u32,
  opaque_ref_count: u32,
  reserved: u32 = 0,
  opaque_refs: [u32; opaque_ref_count],
  payload: [u8; payload_len],
}
```

Little-endian, alignment 4. Scalars are little-endian widths; `string`/`bytes`
are `len:u32 + bytes`; options are `present:u8 + payload`; tuples/arrays
are `len:u32 + elements`; maps are `len:u32 + (key, value)*`; an opaque
occurrence appears in `opaque_refs` as a global pin and is encoded in the
payload as its opaque-table reference. Status-dependent decode:

- `OK` — the payload is the row-shape encoding of the declared answer
  type;
- `FAILED` — the payload is a bounded `TrapPacket` (see [diagnostics](diagnostics.md#trap-messages) and [the execution
  engine](../core-concepts/the-engine.md));
- `CANCELLED` — empty.

A core-lane provider result block carries a 16-byte `ResultBlockHeader {
status: u32, reserved: u32, payload_len: u64 }` followed by the raw
provider payload (local opaque handles for OK, `TrapPacket` for FAILED,
empty for CANCELLED). This ABI is the `web-wasm` artifact wire;
a `wasi` 0.3 component returns the same status/payload codec as a WIT
`outcome { status: u8, refs: list<u32>, payload: list<u8> }` across the
canonical ABI (no raw memory/pointers). The adapter returns a normalized
`ProviderOutcome { status, refs, payload }`, and `ProviderDriver`
normalizes it into a `PacketHeader` packet (translating local→global
opaque handles and building `opaque_refs`).
In-process `kind: "rust"` rows speak no provider wire: the driver decodes
the guest args packet directly to `HostValue`/`HostOpaque`/handles and
invokes the Rust row, then encodes its `HostValue`/`Trap` result into the
same normalized packet/token path so the runtime adapter does not
special-case Rust providers. Protocol/pointer validation, free-once
semantics, and status tables live in
[providers](providers.md#result-blocks-and-packet-format-core-lane).

### Two hops, receiver-side backing

An external provider boundary has two hops:

```text
guest rut (wasm memory) --hop 1--> host Rust (rut-host) --hop 2--> provider artifact
    rut cell owned here              routing/translation          handler owned here
```

`kind: "rust"` rows and host-initiated `call_offer` are one hop. The law
holds per hop: each side keeps its own storage; the wire carries only the
encoded value representation; the receiving side builds its own
`Rut*Handle` values over its own local backing buffer. Hop 1 decodes the
guest packet over a host-owned buffer; hop 2 re-encodes the provider
payload and the provider SDK decodes handles over the provider-local
args buffer. On the result path the mirror runs back, and the guest
`decode_value` copies the wire representation into guest cells. No
pointer, guest cell, or host allocation is shared across a hop.

## `opaque` — the one cell the host holds

There are two opaque layers ([opaque](opaque.md)):

1. **The language erasure box** — an ordinary runtime heap cell holding
   any rut value; `opaque(v)` seals it, `opaque::downcast::<T>(o)` checks
   it. It is never itself a host pointer.
2. **The host opaque token** — `HostOpaque`: one global handle in
   `rut-host`'s one shared `OpaqueTable` (refcount + generation + an
   entry that is either a provider-local `(provider, local)` handle or an
   in-process Rust `Arc<dyn Any + Send + Sync>` payload).
   - An external provider row takes/returns a provider-local `u32` handle
     (0 = null); the table maps it to the global refcounted handle and
     dedupes `(provider, local)`. A rut erasure box carrying a provider
     handle crosses a provider row as that provider's local handle; a
     non-nil rut erasure box with no provider handle crossing a provider
     row faults `Invalid`; `opaque(nil)` crosses as provider null handle
     `0`.
   - An in-process `kind: "rust"` row takes/returns `HostOpaque` directly:
     `HostOpaque::new<T: Send + Sync + 'static>(v)` mints a payload entry
     in the same table, `HostOpaque::nil()` is the nil token (`is_nil()`,
     handle 0), and `downcast<T>(&self) -> Result<Arc<T>, Trap>` reads the
     concrete payload. A non-nil rut erasure box without a Rust-hosted
     payload — and a provider-local handle — crossing a rust row faults
     `Invalid`; downcast on nil, a foreign/stale handle, or a wrong type
     faults `Invalid`. Async row arguments retain their opaque payload
     pins for the future's lifetime.

`HostOpaque` operations:

| action | meaning |
|---|---|
| `HostOpaque::new(v)` | mint a Rust payload entry behind a fresh global handle |
| `HostOpaque::nil()` / `is_nil()` | nil token (handle 0; clone/drop are no-ops) |
| `HostOpaque::downcast::<T>()` | read the Rust payload as `Arc<T>`; nil/non-payload/foreign/stale/wrong-type is `Err(Trap)` `Invalid` |
| `HostOpaque::handle()` | current global handle (`0` for nil); stale token is `Err(Trap)` |
| clone | retain the global table refcount |
| last drop (provider-local entry) | remove the entry and queue `(provider, local)` release; flushed at the boundary or by reset |
| last drop (Rust payload entry) | remove the entry and drop the `Arc` payload once |
| drop after reset | generation-checked no-op — never queues into a recreated table |
| use after reset | `Err(Trap)` (stale token) |
| `HostValue::Opaque` / packet encode | retains/records one `opaque_refs` entry |

Pins transfer exactly once: a successful packet decode transfers each pin
to the decoded guest cell/`HostOpaque` (no extra retain); failed/unknown/
late/cancel paths release each pin via `opaque_drop`/the driver once. On a
terminal reset the `OpaqueTable` generation is bumped as the sole release
authority and every still-live entry is drained once: provider-local
handles queue their `opaque_drop`, and remaining Rust payload entries are
removed so their `Arc` drops exactly once before provider reset/recreate.

## The two-channel law

A rut entry typed `-> (?T, err)` decodes as `(Option<T>, RutStringHandle)`:

- A **returned err is data**: it crosses in the pair's second component as
  a `RutStringHandle`; `err.is_empty()`/`err.as_str()` work on the handle and
  an owned `String` is obtained only by `err.to_string()`. The convention
  belongs to the caller: empty err + a value = success; empty err + nil =
  "not found"; non-empty err = "failed".
- A **trap/fault is drift**: it stays on the loud channel
  (`Err<Trap>` from the engine, or a `FAILED` packet) and never fills an
  err field. The two channels are never merged. In the browser envelope,
  `err` and `trap` are separate keys; `trap` never fills `err`.

## Calling in

```rust
use rut_host::{HostEngine, RutArrayHandle, RutBytesHandle, RutMapHandle, RutStringHandle};

// offer function half(x: float64) -> float64
let y: f64 = engine.call_offer("half", (2.0,))?;

// offer function find(id: int64) -> (?string, err) — the two-channel shape
let (name, err): (Option<RutStringHandle>, RutStringHandle) =
    engine.call_offer("find", (7i64,))?;
if !err.is_empty() { /* err.as_str() is the message; err.to_string() copies */ }

// offer function serialize() -> string: borrow, slice, and copy explicitly
let rendered: RutStringHandle = engine.call_offer("serialize", ())?;
println!("{}", rendered.as_str());                 // borrow, no copy
let part = rendered.slice(1, 4);                   // shared handle, no copy
let owned: String = rendered.to_string();          // explicit copy

// bytes, arrays, and maps cross as shared handles too
let payload: RutBytesHandle = engine.call_offer("payload", ())?;
let window = payload.slice(0, 4);                  // no copy
let bytes: Vec<u8> = payload.to_vec();             // explicit copy

// producer construction is explicit too
let xs = RutArrayHandle::from_vec(vec![1i32, 2, 3]);
let labels = RutMapHandle::from_entries(vec![(RutStringHandle::from("a"), 1i32)]);
let echoed: RutArrayHandle<i32> = engine.call_offer("echo", (xs,))?;

// passes are handles/values over receiver-side backing: packets are encoded
// by the engine into the guest temp arena, decoded by the guest, and freed
// after the call
let container: rut_host::HostOpaque = engine.call_offer("create", ())?;
engine.call_offer::<_, ()>("push", (container.clone(), 7))?;
```

- `call_offer::<A, R>(offer, args)` converts the args under the offer's
  declared parameter shapes, runs, and decodes the answer under the
  declared return. A shape mismatch returns a `Trap` naming both sides.
  Result handles point at the receiver-side packet backing; `.to_string()`
  / `.to_vec()` is the explicit copy exit.
- `call_offer_value` is the untyped twin over `HostValue`.
- There is no fuel-resume API and no suspended frame: `OutOfFuel` is
  terminal;
  a fresh `call_offer` runs with the persisted fuel budget
  (`set_fuel` renews it while idle).

## ABI encoding and the provider writer

The `rut-provider` crate is the external artifact provider authoring SDK
(exposing `Wire`/`Cursor` for external row handlers): core ABI v1 exports
for `web-wasm`, and `wit-bindgen` component exports for the
`wasm32-wasip3` lane against `rut:provider@1.0.0`; `rut-abi::packet`/
`provider` and the WIT file own the byte formats and shapes. Row handlers
receive `RutStringHandle`/`RutBytesHandle`/`RutArrayHandle`/`RutMapHandle`
for `string`/`bytes`/`[T]`/`map<K, V>`; `Cursor` owns a shared `Rc`-backed
backing buffer (`from_vec` moves a provider args buffer without copying;
`new(&[u8])` copies once), so decoded handles view it with no per-value
copy and can outlive the immediate call. The wire format is unchanged
(`string`/`bytes` `len:u32+bytes`, arrays `len:u32+elements`, maps
`len:u32+(key,value)*`). One shared encoder
(`rut_abi::provider::{encode_descriptor, row_hash}`) serves compiler
demand generation, the external SDK metadata, and the `rut_host::rust`
builder (which derives row hashes/shapes through `HostShape` instead of
hand-written hashes) — no second hash/encoding implementation exists.

## Cross-links

- Declaring the rows and providers: [host functions](host-fns.md),
  [providers](providers.md).
- Wrapping host state in rut structs: [native containers API surface](native-containers.md).
- Async bodies and the host-future bridge: [the host futures bridge](host-futures.md).
- Budgets and traps: [resource limits](resource-limits.md).
