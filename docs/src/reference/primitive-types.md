# Primitive types

The primitive types, the one sharing regime, and integer semantics.

## The type table

| Group | Types | Notes |
|---|---|---|
| unsigned int | `uint8` `uint16` `uint32` `uint64` | fixed width |
| signed int | `int8` `int16` `int32` `int64` | two's complement |
| float | `float32` `float64` | IEEE 754 |
| misc | `boolean` | |
| text | `string` | immutable UTF-8, length-prefixed; compared by content; `s.slice(a, b)` is an O(1) share (see [Slicing and copy-on-write](string-views.md)) |
| binary | `bytes` | immutable, content-compared octet buffer; the engine-level `uint8` array |
| seq | `[T]` | mutable, growable heap array — shared; runtime length, `push`/`pop` (see [Built-in generic types](builtin-generic-types.md)) |
| keyed | `map<K, V>` | the one keyed table — keys admitted by a closed set; a set is `map<K, nil>` (see [below](#keyed-tables--mapk-v)) |
| nullable | `?T` | nil-able cell; `nil` is the null (see [By-reference and nullable](by-reference-and-nullable.md)) |
| erasure | `opaque` | the erasure box (see [opaque — erasure and downcast](opaque.md)) |
| user | `struct` records | shared cell handles (see [Structs and records](structs.md)) |

There is **no character type**: `'x'` does not parse, and `string`
iteration yields one-codepoint `string`s. Codepoints are spelled with
integers:

| Member | Meaning |
|---|---|
| `s.code_at(i: int32) -> uint32` | the codepoint at codepoint index `i` (traps out of bounds — the index is a bug, not data) |
| `string::from_code(n: uint32) -> string` | the 1-codepoint `string` for a Unicode scalar value `n` (`0..=D7FF`, `E000..=10FFFF`); any other value faults `Invalid` naming it |
| `string::join(parts: [string]) -> string` | join the elements of a `[string]` in one pass |

Absence is `nil` on a nullable
`?T`.

## Size and members

`.length()` is the sequence member shared by every sequence: `[T]`,
`string` (codepoints), `bytes` (octets). `[T]` also carries `push`, `pop`,
and `slice(from, to) -> [T]` (a copy paid on first write).

`string` members: `length()`, `code_at(i)`, `slice(from, to) -> string`,
`starts_with(head) -> boolean`; type-methods `string::from_code(n) -> string`
and `string::join(parts: [string]) -> string`. `string::from_code(n)` accepts only
Unicode scalar values (`0..=D7FF`, `E000..=10FFFF`); any other value
faults `Invalid` with `string::from_code: not a Unicode scalar value: 0x{hex}`
(lowercase hex), never U+FFFD.
`bytes` members: `length()`, `slice(from, to) -> bytes`; type-methods
`bytes::zeroed(n) -> bytes`, `bytes::from(a: [uint8]) -> bytes`, and
`bytes::concat(a: bytes, b: bytes) -> bytes`. A negative `bytes::zeroed(n)`
length faults `Invalid` with `bytes.zeroed: negative length ({n})`.
These are builtin's
`intrinsic primitive` items — the declared member sets on `intrinsic
primitive string` / `intrinsic primitive bytes`, ambient by kind (no
`import`). The text↔octet
conversions are the **gated codec functions** — `encode_utf8(s) -> bytes`,
`decode_utf8(b) -> (?string, ?string)` (strict: success `(string, nil)`,
failure `(nil, "invalid UTF-8 at octet {i}")`, where `i` is the 0-based
first offending octet), `decode_utf8_lossy(b)
-> string` (the only U+FFFD substitution lane) — resolving only through
`import { .. } from "builtin"`.

`bytes` indexes and iterates like a sequence: `b[i]` is the octet
(`uint8`) and `for (let x of b)` walks the octets. `b.slice(from, to)` mints
an **O(1) share** — a share of the parent's block, an ordinary `bytes`
cell whose bounds are **octet bounds** (`bytes` is octet-exact where
`string` slices are codepoint-exact); a bounds violation traps with the
failing index or range and the length in the message, and every
read goes through the window (`b[i]`, `length()`, iteration, `==`),
exactly as the `string` slice does — see
[String views](string-views.md). `bytes::concat(a, b)` is the fresh
owned join: concatenation materializes, both operands' window bytes
copy out.

## Keyed tables — `map<K, V>`

`map<K, V>` is the one keyed collection: a builtin boot primitive, ambient
by kind like `string`/`bytes` (no `import`, no host package, no embedder row).
The key set is closed — `int8` `int16` `int32` `int64` `uint8` `uint16` `uint32` `uint64`
`boolean` `string` `bytes` — and checked at every concrete `map<K, V>`
formation. Floats are absent (no stable equality contract) and a record
key is refused: encode a custom key canonically to `bytes`. `V` is any
type.

Construction is the record literal with a map head — `map::<K, V>{ .. }`,
or the empty `map::<K, V>{}`. The head may also be a **type alias** whose
target is a map: `type Ages = map<string, int32>;` then `Ages{ "a": 1 }`.
A literal without type arguments (`map{ .. }`) is refused (the map takes
two type arguments). The static forms `map::<K, V>::new()` and
`map::<K, V>::with_capacity(n)` exist for explicit capacity/generic code:
`with_capacity(n)` reserves room for `n` entries up front, and a
negative `n` is a catchable `Invalid` fault.
Every entry spells `key: value`; the members are
`new`/`with_capacity`/`put`/`get`/`has`/`remove`/`length`, where `put`
answers whether the key was newly added.

```rut
type Ages = map<string, int32>;
let ages: Ages = Ages{ "apple": 1, "pear": 2 };

let x = ages["apple"];        // ?int32 — nil means absent
ages["apple"] = 3;            // index write: insert or replace (a statement)
ages["apple"] += 4;           // ages["apple"] = ages["apple"]! + 4
for (const (k, v) of ages) {  // the element is the pair (K, V)
    // k: string, v: int32
}
```

- **Indexing**: `t[k]` answers `?V`; `t[k] = v` is the `put(k, v)`
  operation as a statement. A compound `t[k] op= v` is exactly
  `t[k] = t[k]! op v` — a missing key traps `NilDeref` at the map index,
  the ordinary `?V` assert.
- **Duplicate keys behave as successive puts.** A literal with a repeated
  key (`map::<string, int32>{ "a": 1, "a": 2 }`) or a repeated runtime write
  behaves like successive `put` calls: the last value wins, and `length()`
  counts distinct keys.
- **The `?V` aliasing law**: the table stores the answer box. A hit
  answers the **stored cell**, not a copy; two reads of one key name one
  box until a replace re-stores, and a held alias keeps the old box (and
  its payload) alive after replace/remove.
- **Iteration is unordered.** The map is a hash table, so iteration
  yields every live `(K, V)` pair exactly once in an
  implementation-defined hash order with **no ordering guarantee**; a
  remove-then-reinsert leaves the entry's order unspecified. The walk is
  the snapshot taken when the loop starts. `for (const p of m)` binds
  `p: (K, V)`; `for (const (k, v) of m)` destructures the same element
  in the header. There is no key-only loop for maps.
- **The unit map — a set.** `map<K, nil>` stores keys only:
  `put(k, nil)`/`t[k] = nil` store the key with no value column. A lookup
  `get`/`t[k]` answers `nil` on **both** a hit and a miss (there is never
  a present `?nil` box), `has(k)` discriminates membership, and `t[k]!`
  traps `NilDeref`. Iteration yields `(k, nil)`. This IS rut's set — there is
  no `set` type and no set-literal shorthand; a set literal spells the
  nil value, `map::<string, nil>{ "a": nil }`.

## One regime: primitives by value, everything else shared

Primitives (`uint8..uint64`, `int8..int64`, `float32`/`float64`, `boolean`) and `function` values
copy on assignment, passing, and return — plain slot moves. **Every
other type is a refcounted heap cell handle**: assignment shares, and
mutation through any alias is visible through all of them — struct
instances, `string`, `bytes`, `[T]`, enums, `opaque` boxes,
interface-typed values, `?T` boxes alike. Writing is gated by the
const-binding law (see [Modules and visibility](modules-and-visibility.md)),
never by the sharing.

There is no eager copy: the one materializing op on `bytes` is
**`bytes::concat(a, b)`** (the fresh owned join — both operands'
window bytes copy out; `bytes::from(a)` shares the array's live
window, and the array's first write copies). Bytes is immutable, so
there is no copy member — a "diverged" buffer is a newly built one.
There
is no `&`/`*` syntax anywhere.
`==` on cells is **identity** (the raw slot compare); `string`/`bytes`
compare by content — the full table is in
[Rc and identity](rc-identity.md).

No `box<T>`, no loans: a loan needs an exclusivity proof, and rut has
no borrow checker. The construct is rejected, not deferred. The only
borrows anywhere are host-side `as_str`/`as_slice` views over a boundary
handle's receiver-local backing.

## Tuples and the answer channel

Tuples are first-struct values: type `(A, B)`, value `(a, b)`, numeric
field access `.0`, `.1`, .., destructuring:

```rut
let (lo, hi) = bounds;
function checked_add(self, y: uint8) -> (uint8, boolean);
```

**`(?T, err)` — concretely `(value, ok)` / `(T, string)` — is the answer
channel** for results and errors. The convention is law:

- empty err + a value = **success**
- empty err + `nil` = **"not found"** (a legitimately absent value)
- non-empty err = **failed**

`checked_add`/`checked_sub`/`checked_mul` return `(value, ok)` — `false`
exactly on overflow, `value` the wrapped bits either way.

## Integer semantics

- Overflow in `+ - * <<` **traps** in debug and release. Wrapping
  escapes are compiler-lowered methods, ambient on every integer
  primitive (no `import`):

  | Family | Members |
  |---|---|
  | wrapping (two's complement) | `wrapping_add` `wrapping_sub` `wrapping_mul` `wrapping_shl` |
  | saturating | `saturating_add` `saturating_sub` `saturating_mul` |
  | checked (`(T, boolean)`) | `checked_add` `checked_sub` `checked_mul` |

- Division and remainder by zero trap; `int / int` is integer division
  and `int % int` keeps the dividend's sign (truncating division).
  **`%` and `%=` are integer-only**: float operands are a type error,
  not a runtime operator.
- **Operands must match in type or width.** Arithmetic and bitwise
  operators (`+ - * / % & | ^ << >>`) require two numeric primitives of
  the same width; a width mismatch diagnoses
  ``operands must have equal width: `A` vs `B` — convert first``, and a
  non-numeric operand diagnoses
  ``arithmetic needs numbers — found `X` `` (or the operator's integer
  requirement for `%` and the bit operators). Comparisons require both
  operands to have the same type:
  ``cannot compare `A` with `B` — operands must have the same type``;
  comparing `nil` with a non-nullable diagnoses
  `` `nil` compares only with a nullable — `X` is not `?T` ``; a mixed
  `?T`/`T` compare diagnoses
  ``mixed optional compare — spell `p! == t` or compare the optional with `nil` ``.
  Convert explicitly with `as`.
- **Array repeat and `bytes::zeroed` lengths are non-negative**: `[v; n]`
  with negative `n` faults `Invalid` with `array repeat: negative count ({n})`,
  and `bytes::zeroed(n)` with negative `n` faults `Invalid` with
  `bytes.zeroed: negative length ({n})`; `0` is a legal empty result.
  (Map `with_capacity` has its own capacity check above.)
- A leading `-` on a numeric literal is part of the literal, not a
  runtime negation: signed MIN literals (`-128int8`, `-32768int16`,
  `-2147483648int32`, `-9223372036854775808int64`) are legal, and a negative
  literal into an unsigned type diagnoses
  ``integer literal -5 does not fit `uint32` `` at the literal, never a
  runtime trap.
- Conversions are only the explicit numeric cast `expr as T` (numeric
  primitives on both sides; see the cast matrix in
  [Literals and inference](literals-and-inference.md)). There are no
  implicit numeric conversions at all.
