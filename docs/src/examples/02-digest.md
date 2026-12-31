# 02 — Digest

The byte-level example, in the shape of
[00 — Todolist](00-todolist.md) and [01 — Sort](01-sort.md) — with a
twist: this time the embedder is also the **oracle**. `src/index.rut` is
a byte-level library written in pure rut:

- **encodings** — hex (encode/decode, case-insensitive) and base64
  (standard + URL-safe alphabets, padding, invalid-input rejection)
- **crypto digests** — MD5, SHA-1, SHA-256, SHA-512 behind one
  `when`-on-string dispatcher
- **hashmap hash keys** — CRC-32, FNV-1a 32/64, djb2, sdbm
- **JSON** — decode to an `opaque` tree, encode back, round-trip,
  with numbers stored as verbatim lexemes so round-trips are exact;
  the encode half drives the pure-rut `json` package's `JsonWriter`

Nothing in the rut file trusts itself: the Rust host cross-checks
every algorithm against independent crates (the RustCrypto hash
family, `base64`, `crc32fast`, `serde_json`) on canonical test
vectors *and* on deterministic pseudo-random inputs at every
padding-edge length, plus a 64 KiB stress blob. `index.rut` knows
nothing about the crates; only the host compares.

## Run it

```sh
cargo run -p digests       # from the repo root
cargo test -p digests      # the oracle, asserted
```

The run prints one verified row per check — abridged:

```text
hex([114, 117, 116, 33]) = 72757421
b64([102, 111, 111, 98, 97, 114], url=false) = Zm9vYmFy  OK
digests, rut vs crates:
  md5     empty         fuel    <n>  d41d8cd98f00b204e9800998ecf8427e  OK
  sha256  "abc"         fuel    <n>  ba7816bf...f20015ad  OK
  md5     1 KiB lcg(42) fuel   <n>  d6c1961991b0106647e36ca4ba12d345  OK
sample_doc -> {"name":"rut","version":0.2,"tags":["tiny","fast","verified"],...}
serde_json parses it: OK
hash keys over that JSON text:
  crc32   eccc5960  OK
  fnv1a64 8ba697141da02e83  OK
hex_dec("zz")   = "hex: invalid character at index 0"
json_dec("{,}") = "json: expected a key string at index 1"
digest("md4")   = "unknown algorithm: md4"
every row agrees: OK
fuel used: <n> of 50000000
```

## Code tour

### The integer surface is enough for real algorithms

`index.rut` runs on hex literals, `uint32`/`uint64`, the wrapping family,
and signedness-correct shifts. CRC-32 is the compact showcase —
table-free, bitwise, and exactly the textbook loop. The offer surface is pure
rut — no host, no manifest — so it runs on its own, here checked
against the algorithm's canonical test value:

```rut
import { encode_utf8 } from "builtin";
import { Logger } from "ink";

offer function crc32(data: bytes) -> uint32 {
    let crc: uint32 = 0xFFFFFFFFuint32;
    for (let b of data) {
        crc = crc ^ b as uint32;
        for (let k = 0; k < 8; k += 1) {
            if ((crc & 1) == 1) {
                crc = (crc >> 1) ^ 0xEDB88320uint32;
            } else {
                crc = crc >> 1;
            }
        }
    }
    return crc ^ 0xFFFFFFFFuint32;
}

offer function main() {
    let log = Logger::new("crc");
    let vector = encode_utf8("123456789");   // the canonical CRC-32 test vector
    let v = crc32(vector); let v2 = crc32(vector) == 0xCBF43926uint32; log.info(f"crc32(vector) = {v} — check value 0xCBF43926: {v2}");
}
```

```text
crc32(vector) = 3421780262 — check value 0xCBF43926: true
```

SHA-512 is the demanding one: its 64-bit rotations need `>>` to be a
*logical* shift on `uint64` and `wrapping_shl` to truncate to the operand
width. The FNV/djb2/sdbm trio, by contrast, deliberately never shifts
a 64-bit word — `wrapping_mul`, `wrapping_add`, and `^` carry them,
showing how far the primitive surface alone goes.

### `bytes` crosses directly; `opaque` appears exactly once

Byte payloads need no wrapper — `bytes` is in the crossing set, so
`offer function hex_enc(data: bytes) -> string` takes a host byte slice
head-on ([primitive types](../reference/primitive-types.md)). The one
erasure in the file is the JSON tree's child slots: enums carry no data,
so the tree is a tagged union by hand, and this example **chooses** to
box the children in `opaque` — a recursive struct
(`struct Json { arr: Vec<Json>; .. }`) is legal too, so the erasure here
is the example's choice, not a recursion requirement
([opaque — erasure and downcast](../reference/opaque.md),
[structs and records](../reference/structs.md)):

```rut
enum JTag { Null, False, True, Num, Str, Arr, Obj }

struct Json {
    tag:  JTag;
    num: string;          // verbatim lexeme — exact round-trips, no
    string: string;          // float formatting anywhere in this file
    arr:  [opaque];
    keys: [string];
    vals: [opaque];
}
```

Storing numbers as their **verbatim lexemes** is what makes
round-trips exact: `-3e2` decodes and re-encodes as `-3e2`, with no
float formatting anywhere in the file.

### The encode half rides the `json` package's writer

The encode side is not private code: `Json`'s inherent `encode` method
drives the `json` package's `JsonWriter` — the writer owns the grammar,
escaping, and depth cap, and the member owns this tree's shape
([builtin and the packages](../reference/packages.md)). The tree is a
tagged union with no public fields, so it drives `JsonWriter` directly
rather than the reflection walker (which serializes `public` fields and
offers `OverriddenJsonCodec` for a custom shape):

```rut
import { JsonWriter } from "json";
import { Logger } from "ink";

enum JTag { Null, False, True, Num, Str, Arr, Obj }

struct Json {
    tag: JTag;
    num: string;
    string: string;
    arr: [opaque];
    keys: [string];
    vals: [opaque];

    public function encode(self, w: JsonWriter) -> nil {
        when (self.tag) {
            JTag::Null -> { w.null(); },
            JTag::False -> { w.boolean(false); },
            JTag::True -> { w.boolean(true); },
            JTag::Num -> { w.number(self.num); },
            JTag::Str -> { w.string(self.string); },
            JTag::Arr -> {
                w.begin_array();
                for (let i = 0; i < self.arr.length(); i += 1) {
                    let ae: Json = opaque::downcast::<Json>(self.arr[i])!;
                    ae.encode(w);
                }
                w.end_array();
            },
            JTag::Obj -> {
                w.begin_object();
                for (let i = 0; i < self.keys.length(); i += 1) {
                    w.key(self.keys[i]);
                    let ve: Json = opaque::downcast::<Json>(self.vals[i])!;
                    ve.encode(w);
                }
                w.end_object();
            },
        }
    }
}

offer function main() {
    let log = Logger::new("digest");
    let w = JsonWriter::new();
    let doc = Json {
        tag: JTag::Num,
        num: "-3e2",
        string: "",
        arr: [],
        keys: [],
        vals: [],
    };
    doc.encode(w);
    let (text, err) = w.finish();
    if (err == nil) {
        log.info(text!);
    }
}
```

```text
-3e2
```

The `json_roundtrip` offer then mints `JsonWriter::new()`, calls
`encode(w)` on the tree, and flattens `w.finish()`'s `(text, err)` pair
into its answer. The decode half stays a private cursor parser (strings
iterate as codepoints, so the source is split once into single-char
strings and walked by index) — and every decode error is an honest
string value, never a trap:

```text
hex_dec("zz")   = "hex: invalid character at index 0"
b64_dec("!*")   = "base64: invalid character `!`"
json_dec("{,}") = "json: expected a key string at index 1"
```

### The host oracle, in miniature

The host keeps three-line reference implementations for the hash keys
with no canonical crate, and crates for everything else — then
compares:

```rust
// the hash-key trio with no canonical crate: three-line references
fn fnv1a32(b: &[u8]) -> u32 {
    let mut h = 0x811c9dc5u32;
    for &x in b {
        h ^= x as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}
```

The same run executes under 50 M checkpoint units for the demos and
raises to 500 M for the 64 KiB stress blob — budgets are the host's
call, per engine/session. The example's manifest declares `ink` and the
pure-rut `json` package as local path rows (`../../pkgs/...`); `json`
carries no provider artifacts because it has no host rows.

## Takeaways

- The integer surface (hex literals, `uint32`/`uint64`, wrapping ops,
  logical shifts) is enough for MD5-through-SHA-512 — verified, not
  asserted, against independent Rust.
- `bytes` crosses the boundary directly; `opaque` is this example's
  chosen erasure for the JSON tree's child slots — checked at the
  downcast, not a recursion requirement.
- The `json` package is usable from day one: drive its `JsonWriter`
  from your own type's member, or use the reflection walker with
  `OverriddenJsonCodec` for a custom shape ([builtin and the
  packages](../reference/packages.md)).
- Errors are values, and the host-as-oracle pattern is the strongest
  test shape in this chapter.

The oracle pattern returns in [06 — GitHub viewer CLI](06-github-viewer-cli.md),
where the fixture is a recorded HTTP lane instead of hash crates.
