# Literals and inference

Numeric suffixes, the default-width rule, casts, tuple literals,
string literal forms, and the format-string desugaring.

## Inference and conversions

Inference is bidirectional (literal ↔ expected type). A literal without
context defaults to `int32` (integers) / `float32` (floats) — and **the
default is also a ceiling**: an unsuffixed literal adapts to the
expected type only while it fits that default. For signed values that
means unsuffixed negative literals that fit `int32`, including
`int32::MIN` (`-2147483648`), are accepted; past the default ceiling the
literal must carry a suffix.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let a = 10;                // int32 (default)
    let b = 10uint8;              // uint8 via suffix
    let c: uint64 = 10;           // uint64 via annotation — fits the default
    let big = 18446744073709551615uint64;  // past the int32 default: suffix REQUIRED
    // let bad = 13503953896175478587;  // ERROR — exceeds int32, add `uint64`
    log.info(f"{a} {b} {c} {big}");
}
```

```text
10 10 10 18446744073709551615
```

Past the ceiling the literal must declare itself with a suffix, so a
dropped or doubled digit cannot silently re-base a constant. Floats:
magnitude is the trigger, precision is not — `0.1` is fine anywhere;
`1.0e300` needs `float64` even in an `float64` position.

The sign is part of the literal, not a runtime negation: a signed MIN
spelling such as `-128int8`, `-32768int16`, `-2147483648int32`, or
`-9223372036854775808int64` is one legal literal. A negative literal
aimed at an unsigned type (for example `let x: uint8 = -1`) is a **compile
error** — ``integer literal -1 does not fit `uint8` `` — never a runtime trap.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("signed");
    let min_int8 = -128int8;
    let min_int32: int32 = -2147483648;
    let low = -5;
    // let bad: uint8 = -1;   // ERROR — does not fit `uint8`, rejected at compile time
    log.info(f"{min_int8} {min_int32} {low}");
}
```

```text
-128 -2147483648 -5
```

A module constant stores its value in its declared type's
representation: an annotated `float32` constant is an `float32` value (and a
literal initializer converts into it), and `float64` constants are `float64` —
an unannotated float constant defaults to `float64`. Its initializer is a
load-time literal — `Int`, `Float`, `Str` (plain or raw; a raw string
is an ordinary `Str` literal), or `Bool`, with a leading `-` on a float
literal accepted as that literal's exact bit-level negation; any other
operator, call, or collection literal is refused. Constants
live with their package; only an `float64` float module constant crosses
package boundaries (see
[Modules and visibility](modules-and-visibility.md#module-level-const)).

```rut
import { Logger } from "ink";

const PI: float32 = 3.14159float32;
const SCALE: float32 = 1;

offer function main() {
    let log = Logger::new("consts");
    let v = PI > 3.14; log.info(f"{PI} {SCALE} {v}");
}
```

```text
3.14159 1 true
```

Numeric literals: decimal and `0x` / `0b` / `0o`, `_` separators,
suffixes `uint8..uint64 int8..int64 float32 float64` (`3.14159float32`, `0xFF_uint32`).
An out-of-base digit in a `0b`/`0o` literal is consumed with its digit
body into one malformed `Int` token and one diagnostic naming the
offending digit (``invalid digit `2` for base 2 literal``); a base prefix
with no digits (`0x`, `0xG`, `0x_uint8`) draws one
`missing digits after base prefix` row, and the suffix is still scanned
on that malformed token (`0b102uint8`, `0x_uint8`). A literal that
already draws its primary radix/overflow row never adds a second
`invalid numeric suffix` row for a trailing boundary word (`0b102a`,
`0xG`). A numeric suffix boundary is ASCII alphanumeric, `_`, or `$` — a
following non-ASCII word scalar starts a separate identifier. The
non-finite spellings are `inf` / `-inf` / `nan` / `-nan` — the
identifier folds to the float literal in expression position (float64
always; a *type* context may still narrow its use), `-inf`/`-nan` are
ordinary unary negation, and a word in name position stays an ordinary
identifier:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let big = inf;
    let small = -inf;
    let missing = nan;
    let v = big > 1.0e308float64; let v2 = small < -1.0e308float64; let v3 = missing != missing; log.info(f"{v} {v2} {v3}");
}
```

```text
true true true
```

## The cast — `expr as T`

`as` is the **only** numeric conversion. Both the operand and the
right-hand side must be numeric primitives (`uint8..uint64`, `int8..int64`,
`float32`, `float64`); `boolean`, `string`, `bytes`, records, enums, and `?T` are not
castable in either direction — a non-numeric source or target is a
compile error. There are no implicit numeric conversions at all.

The full cast matrix:

| From → to | Rule |
|---|---|
| int → int | keeps the target's low bits; signed targets sign-extend |
| int → float | converts directly to the target float width, rounding to nearest even |
| float → int | truncates toward zero and saturates at the target bounds (`NaN` → `0`) |
| float → float | converts to the target width (`float32` → `float64` exact, `float64` → `float32` demotes) |

A conversion never traps (arithmetic still does).

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let cast = 300 as uint8;      // 44 — keeps the low 8 bits
    let x = 3;
    let y = 4;
    let v = ((x * x + y * y) as float64).sqrt(); log.info(f"{cast} {v}");
}
```

```text
44 5
```

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("casts");
    let exact = 3 as float32;          // 3.0
    let rounded = 16777217 as float32; // 16777216.0 — nearest-even at float32 precision
    let f = -1.9;
    let truncated = f as int32;      // -1 — toward zero
    log.info(f"{exact} {rounded} {truncated}");
}
```

```text
3 16777216 -1
```

`as` binds tighter than `*`, is left-associative (`x as uint32 as uint64`
chains), and its right-hand side is a type-naming position: the parser
accepts any type there, and the typechecker rejects non-numeric types.

## Arrays and repeats

- `[e1, .., en]` has type `[T]` — pure data whose literal allocates the
  array cell; binding the value shares the cell. It infers `T`
  bidirectionally like any literal. Arrays are function-body values: a
  module `const` initializer accepts only the literal forms listed in
  [Modules and visibility](modules-and-visibility.md#module-level-const).
- `[v; n]` is the repeat: `n` slots of the **value** `v` — see
  [Built-in generic types](builtin-generic-types.md).

## Tuples

Tuples are first-struct values: type `(T0, T1, ..)`, value `(a, b, ..)`,
numeric fields `.0` / `.1` / .., and destructuring:

```rut
import { Logger } from "ink";

function divmod(a: int32, b: int32) -> (int32, int32) {
    return (a / b, a % b);
}

offer function main() {
    let log = Logger::new("t");
    let pair = (1, "two");         // (int32, string)
    let (n, s) = pair;
    let v = divmod(7, 2).0; log.info(f"{n} {s} {v}");
}
```

```text
1 two 3
```

The `(value, ok)` / `(T, err)` pair is the language's answer channel —
see [Primitive types](primitive-types.md).

## String literals

Four forms — a plain `"..."` string is always inert (no interpolation
ever happens implicitly):

| Form | Example | Meaning |
|---|---|---|
| plain | `"hi\tname"` | escapes processed: `\t \n \r \b \f \\ \" \uXXXXXX` |
| raw | `r"C:\temp\log.txt"` | **no** escape processing; every byte is literal |
| format | `f"hi {name}, n={n}"` | `{reference}` interpolations, evaluated at runtime |
| multi-line | `r#"..."#`, `f#"..."#` | the `#` count sets the level: newlines are content, `"` needs no escape |

Only the documented escapes are accepted: `\t \n \r \b \f \\ \" \uXXXXXX`.
Plain and format bodies share one escape scanner; every escape diagnostic
spans from the backslash through the escape (`\q`). `\uXXXXXX` requires
exactly six ASCII hex digits naming a valid Unicode scalar (`\u000041` is
`A`, `\u01F600` is 😀); a short or non-hex run is
`invalid \u escape — expected six hex digits` spanning `\u` plus the
valid hex prefix, and a valid six-digit value that names no scalar (a
surrogate or out-of-range value) names that cause. Any other escape —
`\'` and `\0` included — is an `unknown escape`. A backslash at EOF
emits `unterminated escape` at the backslash and then the literal's own
unterminated row at its opener. Raw strings process no escapes at all. Single quotes never spell a character
or any other token: each `'` is a generic
``unexpected character `'` `` diagnostic spanning that one byte, and the
characters between quotes lex as ordinary source (inside a string literal a
single quote is ordinary content).

All three level-0 forms are single-line: the body closes at the first
`"`, and a raw newline anywhere in a level-0 literal's source extent —
including inside a format string's interpolation or a comment there —
terminates it with `unterminated string literal`, `unterminated raw
string literal`, or `unterminated format string` at its opener; the newline
is not consumed, so the next line lexes normally. A block comment cut by
that newline also emits `unterminated block comment` first and records
its consumed partial row in the comment table. At level 0 a backslash
immediately followed by a newline also terminates the literal at its
opener without consuming the newline; at level `n >= 1` the same pair is
an `unknown escape` anchored at the backslash and the newline stays
content. A forgotten close quote fails on its own line. A `\u` escape
stops before a closing quote, raw newline, or EOF and emits its
six-hex-digit diagnostic: a quote still closes the literal and following
source lexes normally, a level-0 newline then terminates the literal at
its opener, and a level `n >= 1` newline stays literal content.

Raw and format do not combine at any level (`rf#"..."#` does not
parse).

## Multi-line literals — `r#"..."#` and `f#"..."#`

The `#` count after `r` / `f` is the literal's **level**. At level
`n >= 1` the body may span lines and closes only at the first `"`
followed by `n` or more `#`s (exactly `n` consumed; a surplus `#` is
an ordinary stray character). Any `"` whose following run of `#`s is
shorter than the level is content — so quotes need no escaping, and a
value that itself contains `"#` just bumps the level
(`r##"a "# b"##` holds `a "# b`).

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("sql");
    let sql = r#"
        select id, name
        from users
    "#;
    let quote = r#"she said "never""#;
    log.info(f#"query:{sql}note={quote}"#);
}
```

```text
query:
        select id, name
        from users
    note=she said "never"
```

- **Verbatim law**: every byte between the delimiters is the value —
  no indentation stripping, no leading/trailing-newline magic. The
  newline right after `r#"` is part of the value, as is the indented
  closing line.
- **Values are LF-only**: raw source line breaks decode to `\n` in the
  value, so a multi-line value never contains `\r` (spans still index the
  raw source bytes).
- **`f#"..."#` is the format string under the same body law**: documented
  escapes and `{{`/`}}` work exactly as at level 0, literal chunks and
  interpolation trivia (whitespace and comments) may span lines, and every
  interpolation holds one reference (`self` or a `::` path). Comments are
  ordinary lexer trivia: `f#"a={n /* x\ny */}"#` is valid.
- The formatter reprints the literal VERBATIM — the author's hash
  level is spelling, and spelling survives: `r#""#` stays `r#""#` even
  when `r""` would fit. Formatting never re-indents literal content.

## Format literals — `f"..."`

An interpolation is a **reference production**, not a general expression:

```text
Interpolation := '{' Trivia* Reference Trivia* '}'
Reference     := 'self' | Path
Path          := Ident ('::' Ident)*
Trivia        := whitespace | comment
```

- `{ reference }` splices **one reference** — the receiver `self` or a
  `::`-separated `Path` (`name`, `module::MAX`, `Color::Red`). Comments
  and whitespace around the reference are lexer trivia and invisible; the
  reference's AST is its `PathNode` or `SelfNode`. Paths have no generic
  arguments (`<` is a parser diagnostic). An interpolation is not an
  arbitrary expression: a call, method, field `.`, index, literal,
  operator, or trailing token is refused at the offending token with
  `an interpolation holds one reference — write {name}`; an empty or
  whitespace-only interpolation is `an interpolation needs a reference` at
  the `{...}` span; a missing `}` is `expected '}' to close interpolation`
  at the opening `{`. Non-quote invalid interpolations are exactly one
  parser diagnostic and still yield an `InterpolationExpr` whose target is
  `InterpolationRef::Error` — the rest of the literal and the following
  statements parse clean. The lexer never tokenizes a nested literal or
  string inside an interpolation (`r`/`f` are ordinary identifiers and
  `#` is ordinary source): a `"` closes the interpolation window at `{`
  without consuming the quote, and the enclosing format body resumes on
  that quote (level 0 closes the format there; level `n >= 1` closes only
  on a full `n`-hash delimiter, otherwise the quote and its shorter hash
  run are format content and the format body stays open). When the format
  closes, the remainder lexes at root — so a level-0 nested-quote input
  reports the missing `}` at `{` followed by root-level parser cascade
  rows. Bind a computed expression to a local first:
  `let m = n + 1; f"value={m}"`.
- `Self` is a type spelling and record-literal head, reserved as a name
  everywhere else: `f"{Self}"` draws the ordinary interpolation row
  `an interpolation holds one reference — write {name}` at the `Self` token,
  and value-position `Self` draws the ordinary name-gate
  ``expected a path segment, found `Self` `` diagnostic; use `self` for
  the receiver or `Self { .. }` for the constructor literal.
- Comments are trivia: `f"{ n /* a comment */ }"` is valid. A level-0
  literal is single-line across its whole source extent — a raw newline
  inside its interpolation or inside a comment there is the ordinary
  `unterminated format string` at the `f"` opener, with no parser row
  (the unwound literal discards its pending interpolation window, so no
  `InterpolationTok` is emitted; quote/EOF unterminated windows are
  preserved as `FPart::Interpolation`). At
  level `n >= 1` newlines and comments may span lines:
  `f#"a={n /* x\ny */}"#` is valid, and its raw span keeps the comment.
- `{{` and `}}` are literal braces; a lone `}` is refused with
  ``unmatched `}` in format string — write `}}` for a literal brace``.
  Escapes work exactly like plain strings — documented escapes only,
  unknown escapes refused, anchored at the backslash.
- The formatter reprints the literal verbatim and each interpolation
  verbatim from its `InterpolationExpr.span` source slice (braces, spacing
  and comments preserved); it never scans for braces or re-derives the
  reference.
- The literal desugars at compile time to a concatenation of the literal
  chunks and one `string(x)` conversion per reference — an engine
  per-type formatting call, no runtime parsing:

```text
let m = n + 1;
f"value={m}"   ->   concat("value=", string(m))
```

A valid runnable sample:

```rut
import { Logger } from "ink";

enum Color { Red, Green }

offer function main() {
    let log = Logger::new("fstr");
    let n = 3;
    let m = n + 1;
    let s = f"value={m}";              // bound reference
    let c = f"{ n /* a comment */ }";  // comments are trivia
    let ml = f#"a={n /* x
y */}"#;                             // valid at level >= 1
    let red = f"{Color::Red}";         // enum-member path reference
    log.info(s);
    log.info(c);
    log.info(ml);
    log.info(red);
}
```

The grammar in source form, with the one-diagnostic errors:

```text
f"{n}"                    valid
f"{ n /* a comment */ }"  valid: comments are trivia
f"{module::MAX}"          valid: a `::` path reference
f"{Color::Red}"           valid: an enum-member path reference
f"{self}"                 valid: the receiver reference
f#"a={n /* x
y */}"#                   valid at level >= 1: comments may span lines

f"x={}"            error: an interpolation needs a reference
f"x={n"            error: expected '}' to close interpolation        (at `{`)
f"x={n + 1}"       error: an interpolation holds one reference — write {name} (at `+`)
f"x={a.b}"         error: an interpolation holds one reference — write {name} (at `.`)
f"x={f()}"         error: an interpolation holds one reference — write {name} (at `(`)
f"x={Self}"        error: an interpolation holds one reference — write {name}  (at `Self`)
f"a={n /* x
y */}"                 error: unterminated format string   (level 0, at `f"`)
```

Types that render inside an interpolation and their rendering:

| Type | Rendering |
|---|---|
| ints | decimal, `-` for negatives |
| `float32`/`float64` | shortest round-trip decimal: plain decimal while the first significant digit's exponent is -6..=20 (`3.5`, `0.1`, `1e20` as full digits), scientific `d[.ddd]e[e]` outside it (`1e22`, `1e300`, `1e-300`; trimmed fractional zeros, no `+` or leading exponent zero); `NaN`, `inf`, `-inf`, `-0` keep their spellings |
| `boolean` | `true` / `false` |
| `string` | contents, verbatim |
| enum | member name (`Color::Red` → `"Red"`) |

Everything else — struct values, arrays, `?T`
boxes, `opaque`, tuples — is a **compile error** inside `f"..."`
(preventing accidental implementation-detail printing):
`` `Point` is not formattable inside f"..." — write a `to_string() -> string` method on the type and call it in the interpolation, or bind a `string` first ``.
A `Future<T>` reference gets the shared cold-future `await`/`launch_future`
hint instead (see [Async and await](async.md#discarded-futures-and-value-position-hints)).
Route developer output through your host logger (for example the `ink`
package's `Logger::debug(f"...")`).

The accumulator idiom `out = f"{out}{chunk}"` is recognized by the
compiler and appends in place — amortized O(1) instead of copying the
whole prefix per step, linear in the total output. When pieces are
collected across calls (a tokenizer or encoder threading text through
many functions), keep a `[string]` and join once with `string::join`
([packages](packages.md)); the local binding form is the optimized path.
