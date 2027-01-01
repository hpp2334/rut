# Values and variables

Every value in rut has a type, and every type is known at compile time.
This chapter covers the primitive types, how literals infer their types,
how bindings work, and the one rule that organizes everything else:
**primitives copy, every other value is a shared cell**.

For the full grammar of literals and inference rules, see
[the reference on literals and inference](../reference/literals-and-inference.md).

## The primitive types

| Group | Types | Notes |
|---|---|---|
| unsigned integers | `uint8` `uint16` `uint32` `uint64` | fixed width |
| signed integers | `int8` `int16` `int32` `int64` | two's complement |
| floats | `float32` `float64` | IEEE 754 |
| boolean | `boolean` | `true` / `false` |
| text | `string` | immutable UTF-8, compared by content |
| binary | `bytes` | immutable octet buffer, compared by content |
| erased | `opaque` | a box holding any value — see [errors and optionality](errors.md) |

There is no character type. A `string`
iterates as one-codepoint `string`s, and codepoints read as `uint32`
(`s.code_at(i)`) — see
[string slicing and views](../reference/string-views.md).

## Variables: `let` and `const`

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("vars");
    let a = 10;          // a mutable binding — the default
    a = 30;              // OK — `let` may reassign
    const b = 10;        // a const binding — the opt-out
    // b = 20;           // ERROR: a `const` binding is not reassignable
    b;
    log.info(f"a={a} b={b}");
}
```

```text
a=30 b=10
```

Mutability is the default: a `let` binding may be reassigned, written
through (`p.x = 3`), and indexed into (`xs[0] = 7`). `const` is the
opt-OUT, and it is shallow: it refuses only the binding's own
reassignment (`b = 20`), while writes through the value (`p.x = 3` on
a `const p`) stay legal. Sharing is not gated at all — two bindings
can name the same value, and either may write.

The same `const` keyword also declares a **module constant** at module
scope — `const NAME: T = value;`, with a load-time literal initializer:
`Int`, `Float`, `Str` (plain or raw — a raw string is an ordinary `Str`
literal), or `Bool`, with a leading `-` accepted on a float literal;
operators (other than that float sign), calls, and collection literals
are refused (see
[Modules and visibility](../reference/modules-and-visibility.md#module-level-const)).
`let` is a function-local binding; a module-scope `let` is a diagnostic
naming the `const` fix.

Every type has a zero value: `0` for numbers, `false` for `boolean`, the
empty string, `nil` for nullables. But nothing fills a record literal's
fields for you: a literal must cover every field — spelled in the
literal, or covered by the field's declared initializer (see
[enums and structs](types.md)).

## Numbers

An unsuffixed integer literal defaults to `int32`; an unsuffixed float
defaults to `float32`. The default is also a *ceiling*: a literal adapts to
the expected type only while it fits the default.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("numbers");
    let a = 10;                        // int32
    let b = 10uint8;                      // uint8 via suffix
    let c: uint64 = 10;                   // uint64 via annotation — 10 fits
    let big = 18446744073709551615uint64; // past the int32 default: suffix required
    let d = 1.5;                       // float32
    let d64: float64 = 1.5;                // float64 via annotation
    let hex = 0xFF_uint32;                // 0x / 0b / 0o bases, _ separators
    log.info(f"a={a} d={d} d64={d64} hex={hex} big={big}");
}
```

```text
a=10 d=1.5 d64=1.5 hex=255 big=18446744073709551615
```

Conversions are explicit casts only: `expr as T`, with numeric
primitives on both sides (there are no implicit numeric conversions and
no casts to or from `boolean`/`string`/`bytes`). Casts never trap — int→int
keeps the low bits, int→float rounds to nearest even, float→int
truncates toward zero and saturates — see the full cast matrix in the
reference.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("casts");
    let cast = 300 as uint8;   // 44 — keeps the low 8 bits
    log.info(f"cast={cast}");
}
```

```text
cast=44
```

Arithmetic has a few sharp edges:

- **Mixed-width arithmetic does not mix.** Both arithmetic operands
  must have the same width — convert one side with `as` first. `let
  total = 0.0;` makes an `float32`, and adding an `float64` to it is a type
  error; annotate `let total: float64 = 0.0;` when you mean double precision.
  The equal-width wording is for arithmetic/bit operators only;
  equality has its own comparison wording below.
- **`%` and `%=` are integer-only.** Float operands are a type error,
  not a runtime operator.
- **Negative literals belong to signed types.** The sign is part of the
  literal: signed MIN values like `-128int8` are legal, while a negative
  literal into an unsigned type (`let x: uint8 = -1;`) is a compile error
  (``integer literal -1 does not fit `uint8` ``), not a runtime trap.
- **Overflow, division or remainder by zero, and out-of-bounds indexing
  trap.** For the explicit non-trapping ladder (`wrapping_add`,
  `saturating_mul`, `checked_add`), see [the packages](packages.md).

## Text: plain, raw, and format strings

Four literal forms. A plain string is always inert — no interpolation
ever happens implicitly.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("text");
    let name = "rut";
    let s = "hi\tname";              // plain: escapes processed
    let raw = r"C:\temp\log.txt";    // raw: every byte is literal
    let t = f"hi {name}!";           // format: interpolation references evaluated
    log.info(f"{s} | {raw} | {t}");
}
```

```text
hi	name | C:\temp\log.txt | hi rut!
```

Plain and format strings share the same documented escapes —
`\t \n \r \b \f \\ \"` and `\uXXXXXX` (exactly six ASCII hex digits
naming a valid Unicode scalar); any other escape (`\'`, `\0`, …) is an
`unknown escape` diagnostic. Raw strings process no escapes.

In an f-string, `{ reference }` splices **one reference** —
`Interpolation := '{' Trivia* Reference Trivia* '}'`,
`Reference := 'self' | Path`, `Path := Ident ('::' Ident)*` — the receiver
`self` or a `::`-separated path such as `name` or `Color::Red`; bind any
computed expression to a local first (`let n = base + 1; f"{n}"`).
Comments and whitespace inside `{ ... }` are trivia. `Self` is a type
spelling, not a value reference — use `self`. `{{` and `}}` are literal
braces; a lone `}` is refused with
``unmatched `}` in format string — write `}}` for a literal brace``.
An interpolation never holds a call, operator, field, index, literal, or
nested string/format literal. The lexer does not tokenize nested
literals or strings inside an interpolation: a `"` there closes the
interpolation window at `{` and the format body resumes on that quote
(level 0 closes the format there; higher levels close only on the full
hash delimiter). Non-quote invalid interpolations are one parser
diagnostic at the offending token or opener (`an interpolation needs a
reference`, `an interpolation holds one reference — write {name}`,
`expected '}' to close interpolation`); nested-quote input reports the
missing-`}` row at `{`, and when the quote closes the format (level 0 or a
full hash delimiter) the root-level remainder may add cascade rows. A
level-0 literal is single-line — a newline anywhere in it, including
inside an interpolation or comment, is an `unterminated format string`
diagnostic at the opener; at level `#` and above, newlines and comments
may span lines.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("text");
    log.info(f"open{{close}} braces");   // prints: open{close} braces
}
```

```text
open{close} braces
```

What an f-string can render: integers (decimal), floats (shortest
round-trip decimal: plain `3.5`, `0.1`, `1e20` while the first
significant digit's exponent is -6..=20, scientific `1e22`, `1e300`,
`1e-300` outside it; `NaN`, `inf`, `-inf`, `-0` keep their spellings),
`boolean` (`true`/`false`), `string`
(contents), and enum members (their name: `Color::Green` renders
`Green`). Composite values — structs, arrays, tuples, `?T` boxes,
`opaque` — are a compile error inside an f-string:
`` `Point` is not formattable inside f"..." — write a `to_string() -> string` method on the type and call it in the interpolation, or bind a `string` first ``.

### Multi-line literals — `r#"..."#` and `f#"..."#`

The `#` count after `r` / `f` is the literal's level. Level 0 is
single-line (a newline inside it is an error). From one `#` up, the
body spans lines and closes at a `"` followed by that many `#`s —
quotes need no escaping, and every byte between the delimiters is the
value (no indentation stripping: the newline right after `r#"` is
part of the value):

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("text");
    let sql = r#"
        select id, name
        from users
    "#;
    let quote = r#"she said "never""#;
    log.info(f#"query:{sql}quote={quote}"#);
}
```

```text
query:
        select id, name
        from users
    quote=she said "never"
```

`f#"..."#` is the format string with the same body law: documented
escapes and `{{`/`}}` work as usual, lone `}` is refused, chunks and
interpolation comments may span lines, and interpolations reference
`self` or a `::`-separated path (a quote ends the interpolation window and
the format body resumes on it — nested strings are never tokenized
inside an interpolation).
Raw and format still do not combine (`rf#"..."#` does not parse). The
level rules live in [the reference](../reference/literals-and-inference.md).

## Sequences and buffers

The sequence is the heap array `[T]` — growable in place. Build it from
a literal, a repeat, or the empty literal plus `push`:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("arrays");
    let arr = [1, 2, 3];         // [int32] — the literal allocates the cell
    let zero: [uint8] = [0uint8; 34];  // 34 slots of 0
    let v = arr.length(); let v2 = arr[0]; let v3 = zero.length(); log.info(f"len={v} first={v2} zero.len={v3}");
}
```

```text
len=3 first=1 zero.len=34
```

`[T]` is the one sequence type: `let xs: [int32] = []; xs.push(10);`
appends, `pop()` removes and returns the last element (trapping on
empty), and `length()` is the live count. Indexing and `for..of` use the
same fused lowering; a `for` loop snapshots the length at entry, so
pushes in the body do not extend the walk. `slice(from, to)` returns an
ordinary `[T]` sharing the receiver's block — a copy paid on first
write. A repeat count must be non-negative: a negative `[v; n]` count
faults `Invalid` with `array repeat: negative count ({n})` (`0` is a
legal empty array). There is no `import` to name `[T]` —
it is grammar. See [the packages](packages.md) for the full
surface.

`bytes` is the binary primitive. `encode_utf8(s)` turns text into
octets, `decode_utf8_lossy(b)` reads it back (invalid bytes yield
U+FFFD; it is the only U+FFFD substitution lane) — gated builtin functions, imported with `import { .. } from "builtin"` — while
`bytes::zeroed(n)` and `bytes::from(a)` build buffers directly; a
negative `bytes::zeroed(n)` length faults `Invalid` with
`bytes.zeroed: negative length ({n})`:

```rut
import { decode_utf8_lossy, encode_utf8 } from "builtin";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("bytes");
    let b = encode_utf8("rut runs");
    let ok = decode_utf8_lossy(b) == "rut runs";   // true — content comparison
    let v = b.length(); log.info(f"len={v} roundtrip={ok}");
}
```

```text
len=8 roundtrip=true
```

## Sharing: the one rule

Primitives and `function` values **copy** on assignment, argument passing,
and return. **Every other value is a shared cell**: `let q = p` is an
O(1) handle move, and a write through any alias is visible through all
of them.

```rut
import { Logger } from "ink";

struct Point { public x: int32; public y: int32 }

offer function main() {
    let log = Logger::new("sharing");
    let p = Point { x: 1, y: 2 };
    let q = p;          // q and p name ONE cell
    p.x = 4;            // q.x is 4 now
    let x2 = q.x; log.info(f"q.x={x2}");
}
```

```text
q.x=4
```

Equality follows the same split:

| Operands | `==` means |
|---|---|
| numbers, `boolean` | value comparison |
| `string`, `bytes` | content comparison |
| records, tuples, enums, opaque, arrays, maps, closures, interface objects | cell identity — the same cell |
| `?T` | exactly `T \| nil`: `nil` equals only `nil`; two present values as their `T` |

Incompatible equality is a compile error:
``cannot compare `A` with `B` — operands must have the same type``; a
comparison with `nil` against a non-nullable says
`` `nil` compares only with a nullable — `A` is not `?T` ``; a mixed
`?T`/`T` compare says
``mixed optional compare — spell `p! == t` or compare the optional with `nil` ``.

The one materializer on `bytes` is `bytes::concat(a, b)` — a fresh
buffer with the joined octets (there is no copy member: `bytes` is
immutable). There is no generic
copy for any other type; if you need a divergent value, build a new
one.

Absence is `nil` on a nullable `?T` — a nullable peels only through
the postfix assert `e!` — see
[errors and optionality](errors.md).

## Tuples

Records `(A, B)` are first-struct values with numeric fields:

```rut
import { Logger } from "ink";

function divmod(a: int32, b: int32) -> (int32, int32) {
    return (a / b, a % b);
}

offer function main() {
    let log = Logger::new("tuples");
    let (q, r) = divmod(17, 5);   // destructuring
    let t = (1, true);
    let v = t.0; log.info(f"q={q} r={r} t.0={v}");
}
```

```text
q=3 r=2 t.0=1
```

The pair is also rut's standard error channel — the next chapters use
it constantly.

## Put it together

Put this in a module directory and run it: `literals/rut.jsonc` names
the package the program uses, and the program is
`literals/src/index.rut`:

```jsonc
// literals/rut.jsonc
{
  "name": "literals",
  "registry": "https://registry.example",

  "deps": {
    // the pins live in literals/rut.lock — `rut install` writes it
    "ink": { "version": "0.2.0" }
  }
}
```

Save the program as `literals/src/index.rut`, then `rut install literals`
(fetches the url dep and writes `rut.lock`) and
`rut run literals`:

```rut
import { Logger } from "ink";

struct Point { public x: float32; public y: float32 }

function literals(name: string) {
    let log = Logger::new("literals");
    let a = 10;                      // int32 (default)
    let b = 10uint8;                    // uint8 via suffix
    let c: uint64 = 10;                 // uint64 via annotation — fits the default
    let big = 18446744073709551615uint64; // past the `int32` default: suffix REQUIRED
    let cast = 300 as uint8;            // 44 — `as` truncates
    let d = 1.5;                     // float32 (default)
    let e = 1.5float32;                  // float32 via suffix
    let d64: float64 = 1.5;              // float64 via annotation
    let s = "hi\tname";              // plain string: escapes processed
    let raw = r"C:\temp\log.txt";    // raw literal: NO escape processing
    let t = f"hi {name}!";           // format literal
    let ch = "h";                    // a 1-codepoint string
    let arr = [1, 2, 3];         // [int32] — array literal
    let zero: [float32] = [0.0; 1024];     // repeat literal — growable, flat
    let grow = [1, 2, 3];              // array literal
    arr[0] = 7;                      // a write through the binding
    zero[0] = 9.0float32;
    let bin = bytes::zeroed(64);     // 64 zeroed octets
    let p = Point { x: 1, y: 2 };    // record literal: no `new`

    let x2 = p.x; let v = zero[0]; let v2 = grow.length(); let v3 = bin.length(); log.info(f"a={a} e={e} d64={d64} ch={ch} p.x={x2} zero[0]={v} len={v2} bin={v3}");
}

offer function main() {
    literals("rut");
}
```

```text
a=10 e=1.5 d64=1.5 ch=h p.x=1 zero[0]=9 len=3 bin=64
```

Next: [control flow and `when`](control-flow.md).
