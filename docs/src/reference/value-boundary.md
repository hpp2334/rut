# Value boundary and borrows

The one place tagged values exist: the host boundary. Inside the guest,
values are runtime cells with statically known layouts
([reified types](../core-concepts/reified-types.md)); crossing into Rust
materializes checked `HostValue`s and opaque host tokens. The currency of
the boundary is the pinned concrete types in `rut-host`: **`HostValue`,
`HostOpaque`, `HostArgs`, `HostRet`, `Trap`** — plus the normalized
packet wire from `rut-abi`. The internal runtime heap format stays out of
it: nothing exposes a guest cell handle, and there are no borrowed views
or re-entrant calls across the boundary.

## The crossing set

What may cross is a **compile-time property of the surface**. A violation
is a compile error on the declaration or provider row — never a call-time
failure.

- **Parameters and returns** cross over: the primitives (`i8`–`i64`,
  `u8`–`u64`, `f32`, `f64`, `bool`), `str`, `bytes`, and `opaque` — and
  `?T` over any of those, one level deep.
- Tuples cross field-by-field (1..=8 elements); each field must itself
  cross. The whole shape is at most 16 nodes.
- Offer functions follow the same rule in both directions: `?T` crosses iff
  `T` crosses.
- Everything else — structs, `[T]`, interface-typed values, closures —
  stays inside the guest. Seal polymorphic values in the erasure box:
  `opaque(v)` at the call, `opaque::downcast<T>(v)` after
  ([opaque — erasure and downcast](opaque.md)).

## The concrete boundary types

```rust
pub enum HostValue {
    Nil, Bool(bool),
    I8(i8), I16(i16), I32(i32), I64(i64),
    U8(u8), U16(u16), U32(u32), U64(u64),
    F32(f32), F64(f64),
    Str(String), Bytes(Vec<u8>),
    Array(Vec<HostValue>), Tuple(Vec<HostValue>),
    Record { type_name: String, fields: Vec<(String, HostValue)> },
    Option(Option<Box<HostValue>>),
    Opaque(HostOpaque),
}
pub struct HostOpaque { /* private: handle, generation, owner */ }
pub struct Trap {
    pub kind: rut_abi::TrapKind,
    pub message: String,
    pub span_start: u32, pub span_end: u32,
    pub trace: Vec<String>,
    pub truncated: bool,
}
pub struct PolicyError(pub String);
pub struct FuelError(pub String);
pub trait HostArgs { fn into_host_values(self) -> Result<Vec<HostValue>, Trap>; }
pub trait HostRet: Sized { fn from_host_value(v: HostValue) -> Result<Self, Trap>; }
```

`HostArgs`/`HostRet` are implemented for `()`, `bool`, every integer/float
width, `String`, `&str` (args), `Vec<u8>`, `HostOpaque`, `Option<T>` for
supported `T`, `Vec<HostValue>`, and tuples of arity 1..=8 of supported
elements. Conversions validate ranges/UTF-8/shape/handles/present tags
and return `Err(Trap)`.

## Rust ↔ rut type map

| Rust type (typed boundary) | rut type | direction | notes |
|---|---|---|---|
| `i8` `i16` `i32` `i64` | same | both | exact width, little-endian on the wire |
| `u8` `u16` `u32` `u64` | same | both | `u64` is never narrowed through `i64` |
| `f32` `f64` `bool` | same | both | IEEE bits / 1 byte |
| `()` | `nil` | both | the zero payload |
| `String` / `&str` (args) | `str` | both | owned copy on the wire; the wire encoding is `len:u32 + UTF-8 bytes` |
| `Vec<u8>` | `bytes` | both | owned copy; `len:u32 + octets` |
| `HostOpaque` | `opaque` | both | the global handle token; its table refcount transfers/retains |
| `Option<T>` | `?T` | both | wire encoding `present:u8 (0=None,1=Some) + payload` |
| `(A, B, …)` up to 8 | tuple | both | field-by-field under the tuple's field shapes |
| `HostValue` | whatever's declared | both | generic decode/encode |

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

Little-endian, alignment 4. Scalars are little-endian widths; `str`/`bytes`
are `len:u32 + bytes`; options are `present:u8 + payload`; tuples/records/
arrays are `len:u32 + elements`; an opaque occurrence appears in
`opaque_refs` as a global pin and is encoded in the payload as its
opaque-table reference. Status-dependent decode:

- `OK` — the payload is the row-shape encoding of the declared answer
  type;
- `FAILED` — the payload is a bounded `TrapPacket` (see [diagnostics](diagnostics.md#trap-messages) and [the execution
  engine](../core-concepts/the-engine.md));
- `CANCELLED` — empty.

A provider result block carries a 16-byte `ResultBlockHeader { status:
u32, reserved: u32, payload_len: u64 }` followed by the raw provider
payload (local opaque handles for OK, `TrapPacket` for FAILED, empty for
CANCELLED). `ProviderDriver` normalizes that into a `PacketHeader` packet
(translating local→global opaque handles and building `opaque_refs`).
Protocol/pointer validation, free-once semantics, and status tables live
in [providers](providers.md#result-blocks-and-packet-format).

## `opaque` — the one cell the host holds

There are two opaque layers ([opaque](opaque.md)):

1. **The language erasure box** — an ordinary runtime heap cell holding
   any rut value; `opaque(v)` seals it, `opaque::downcast<T>(o)` checks
   it. It is never itself a host pointer.
2. **The host opaque token** — `HostOpaque`: one global handle in
   `rut-host`'s `OpaqueTable` (refcount + generation + private owned
   payload). A rut erasure box carrying a provider handle crosses a
   provider row as that provider's local handle; a non-nil rut erasure
   box with no provider handle crossing a provider row faults `Invalid`;
   `opaque(nil)` crosses as provider null handle `0`.

`HostOpaque` operations:

| action | meaning |
|---|---|
| clone | retain the global table refcount |
| last drop | queue a release in the host table; flushed at the boundary or by reset |
| drop after reset | generation-checked no-op — never queues into a recreated table |
| use after reset | `Err(Trap)` (stale token) |
| `From<HostOpaque>` / packet encode | retains/records one `opaque_refs` entry |

Pins transfer exactly once: a successful packet decode transfers each pin
to the decoded guest cell/`HostOpaque` (no extra retain); failed/unknown/
late/cancel paths release each pin via `opaque_drop`/the driver once. On a
terminal reset the `OpaqueTable` generation is bumped as the sole release
authority and every still-live handle is dropped once before provider
reset/recreate.

## The two-channel law

A rut entry typed `-> (?T, err)` decodes as `(Option<T>, String)`:

- A **returned err is data**: it crosses in the pair's second component;
  the host reads it and acts. The convention belongs to the caller:
  empty err + a value = success; empty err + nil = "not found"; non-empty
  err = "failed".
- A **trap/fault is drift**: it stays on the loud channel
  (`Err<Trap>` from the engine, or a `FAILED` packet) and never fills an
  err field. The two channels are never merged. In the browser envelope,
  `err` and `trap` are separate keys; `trap` never fills `err`.

## Calling in

```rust
// offer function half(x: f64) -> f64
let y: f64 = engine.call_offer("half", (2.0,))?;

// offer function find(id: i64) -> (?str, err) — the two-channel shape
let (name, err): (Option<String>, String) = engine.call_offer("find", (7i64,))?;
if !err.is_empty() { /* "failed" */ }

// passes are owned values: packets are encoded by the engine into the
// guest temp arena, decoded by the guest, and freed after the call
let container: rut_host::HostOpaque = engine.call_offer("create", ())?;
engine.call_offer::<_, ()>("push", (container.clone(), 7))?;
```

- `call_offer::<A, R>(offer, args)` converts the args under the offer's
  declared parameter shapes, runs, and decodes the answer under the
  declared return. A shape mismatch returns a `Trap` naming both sides.
- `call_offer_value` is the untyped twin over `HostValue`.
- There is no fuel-resume API and no suspended frame: `OutOfFuel` is
  terminal;
  a fresh `call_offer` runs with the persisted fuel budget
  (`set_fuel` renews it while idle).

## ABI encoding and the provider writer

The `rut-provider` crate exposes `Wire`/`Cursor` for provider row
handlers; `rut-abi::packet`/`provider` owns the byte formats and shapes.
One shared encoder (`rut_abi::provider::{encode_descriptor, row_hash}`)
serves both compiler demand generation and SDK metadata — no second
hash/encoding implementation exists.

## Cross-links

- Declaring the rows and providers: [host functions](host-fns.md),
  [providers](providers.md).
- Wrapping host state in rut structs: [native containers API surface](native-containers.md).
- Async bodies and the host-future bridge: [the host futures bridge](host-futures.md).
- Budgets and traps: [resource limits](resource-limits.md).
