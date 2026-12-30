# Literals and inference

Numeric suffixes, the default-width rule, casts, tuple literals,
string literal forms, and the format-string desugaring.

## Inference and conversions

Inference is bidirectional (literal ↔ expected type). A literal without
context defaults to `i32` (integers) / `f32` (floats) — and **the
default is also a ceiling**: an unsuffixed literal adapts to the
expected type only while it fits that default. For signed values that
means unsuffixed negative literals that fit `i32`, including
`i32::MIN` (`-2147483648`), are accepted; past the default ceiling the
literal must carry a suffix.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let a = 10;                // i32 (default)
    let b = 10u8;              // u8 via suffix
    let c: u64 = 10;           // u64 via annotation — fits the default
    let big = 18446744073709551615u64;  // past the i32 default: suffix REQUIRED
    // let bad = 13503953896175478587;  // ERROR — exceeds i32, add `u64`
    log.info(f"{a} {b} {c} {big}");
}
```

```text
10 10 10 18446744073709551615
```

Past the ceiling the literal must declare itself with a suffix, so a
dropped or doubled digit cannot silently re-base a constant. Floats:
magnitude is the trigger, precision is not — `0.1` is fine anywhere;
`1.0e300` needs `f64` even in an `f64` position.

The sign is part of the literal, not a runtime negation: a signed MIN
spelling such as `-128i8`, `-32768i16`, `-2147483648i32`, or
`-9223372036854775808i64` is one legal literal. A negative literal
aimed at an unsigned type (for example `let x: u8 = -1`) is a **compile
error** — ``integer literal -1 does not fit `u8` `` — never a runtime trap.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("signed");
    let min_i8 = -128i8;
    let min_i32: i32 = -2147483648;
    let low = -5;
    // let bad: u8 = -1;   // ERROR — does not fit `u8`, rejected at compile time
    log.info(f"{min_i8} {min_i32} {low}");
}
```

```text
-128 -2147483648 -5
```

A module constant stores its value in its declared type's
representation: an annotated `f32` constant is an `f32` value (and a
literal initializer converts into it), and `f64` constants are `f64` —
an unannotated float constant defaults to `f64`. Its initializer is a
load-time literal — `Int`, `Float`, `Str` (plain or raw; a raw string
is an ordinary `Str` literal), or `Bool`, with a leading `-` on a float
literal accepted as that literal's exact bit-level negation; any other
operator, call, or collection literal is refused. Constants
live with their package; only an `f64` float module constant crosses
package boundaries (see
[Modules and visibility](modules-and-visibility.md#module-level-const)).

```rut
import { Logger } from "ink";

const PI: f32 = 3.14159f32;
const SCALE: f32 = 1;

offer function main() {
    let log = Logger::new("consts");
    log.info(f"{PI} {SCALE} {PI > 3.14}");
}
```

```text
3.14159 1 true
```

Numeric literals: decimal and `0x` / `0b` / `0o`, `_` separators,
suffixes `u8..u64 i8..i64 f32 f64` (`3.14159f32`, `0xFF_u32`). The
non-finite spellings are `inf` / `-inf` / `nan` / `-nan` — the
identifier folds to the float literal in expression position (f64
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
    log.info(f"{big > 1.0e308f64} {small < -1.0e308f64} {missing != missing}");
}
```

```text
true true true
```

## The cast — `expr as T`

`as` is the **only** numeric conversion. Both the operand and the
right-hand side must be numeric primitives (`u8..u64`, `i8..i64`,
`f32`, `f64`); `bool`, `str`, `bytes`, records, enums, and `?T` are not
castable in either direction — a non-numeric source or target is a
compile error. There are no implicit numeric conversions at all.

The full cast matrix:

| From → to | Rule |
|---|---|
| int → int | keeps the target's low bits; signed targets sign-extend |
| int → float | converts directly to the target float width, rounding to nearest even |
| float → int | truncates toward zero and saturates at the target bounds (`NaN` → `0`) |
| float → float | converts to the target width (`f32` → `f64` exact, `f64` → `f32` demotes) |

A conversion never traps (arithmetic still does).

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let cast = 300 as u8;      // 44 — keeps the low 8 bits
    let x = 3;
    let y = 4;
    log.info(f"{cast} {((x * x + y * y) as f64).sqrt()}");
}
```

```text
44 5
```

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("casts");
    let exact = 3 as f32;          // 3.0
    let rounded = 16777217 as f32; // 16777216.0 — nearest-even at f32 precision
    let f = -1.9;
    let truncated = f as i32;      // -1 — toward zero
    log.info(f"{exact} {rounded} {truncated}");
}
```

```text
3 16777216 -1
```

`as` binds tighter than `*`, is left-associative (`x as u32 as u64`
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

function divmod(a: i32, b: i32) -> (i32, i32) {
    return (a / b, a % b);
}

offer function main() {
    let log = Logger::new("t");
    let pair = (1, "two");         // (i32, str)
    let (n, s) = pair;
    log.info(f"{n} {s} {divmod(7, 2).0}");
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
| plain | `"hi\tname"` | escapes processed: `\t \n \r \b \f \\ \" \u{...}` |
| raw | `r"C:\temp\log.txt"` | **no** escape processing; every byte is literal |
| format | `f"hi {name}, n={n}"` | Rust-style placeholders, evaluated at runtime |
| multi-line | `r#"..."#`, `f#"..."#` | the `#` count sets the level: newlines are content, `"` needs no escape |

Only the documented escapes are accepted: `\t \n \r \b \f \\ \" \u{...}`.
`\u{...}` is 1–6 hex digits naming a valid Unicode scalar; any other escape
— `\'` and `\0` included — is an `unknown escape` diagnostic. Raw strings
process no escapes at all.

All three level-0 forms are single-line: the body closes at the first
`"`, and a newline inside it is an *unterminated string* diagnostic —
a forgotten close quote fails on its own line.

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
- **Values are LF-only**: the source's CRLF is normalized before
  lexing, so a multi-line value never contains `\r`.
- **`f#"..."#` is the format string under the same body law**: documented
  escapes and `{{`/`}}` work exactly as at level 0, literal chunks may
  span lines, and holes stay single-line (a hole spilling past its line
  is a diagnostic — bind the expression to a name first).
- The formatter reprints the literal VERBATIM — the author's hash
  level is spelling, and spelling survives: `r#""#` stays `r#""#` even
  when `r""` would fit. Formatting never re-indents literal content.

## Format literals — `f"..."`

- `{ expr }` splices **exactly one complete expression**'s value over the
  hole's whole token stream: identifiers, paths, calls, arithmetic,
  record/array/index/postfix forms — nested format literals included
  under `MAX_DEPTH`. Nested plain or raw string literals are refused at
  the opening quote with
  ``nested string literals are not allowed inside an f-string hole — bind it to a name first``
  (bind one to a name first); any token left after the expression is
  refused at its span with
  ``unexpected token in format-string placeholder — the hole holds one expression``.
  The lexer balances braces to find the closing `}`.
- `{{` and `}}` are literal braces; a lone `}` is refused with
  ``unmatched `}` in format string — write `}}` for a literal brace``.
  Escapes work exactly like plain strings — documented escapes only,
  unknown escapes refused. Holes stay single-line at every hash level.
- The literal desugars at compile time to a concatenation of the literal
  chunks and one `str(x)` conversion per placeholder — an engine
  per-type formatting call, no runtime parsing:

```text
f"a={a} b={f(b())}"   ->   concat("a=", str(a), " b=", str(f(b())))
```

Formattable types and their rendering:

| Type | Rendering |
|---|---|
| ints | decimal, `-` for negatives |
| `f32`/`f64` | shortest round-trip decimal: plain decimal while the first significant digit's exponent is -6..=20 (`3.5`, `0.1`, `1e20` as full digits), scientific `d[.ddd]e[e]` outside it (`1e22`, `1e300`, `1e-300`; trimmed fractional zeros, no `+` or leading exponent zero); `NaN`, `inf`, `-inf`, `-0` keep their spellings |
| `bool` | `true` / `false` |
| `str` | contents, verbatim |
| enum | member name (`Color::Red` → `"Red"`) |

Everything else — struct values, arrays, `?T`
boxes, `opaque`, tuples — is a **compile error** inside `f"..."`
(preventing accidental implementation-detail printing):
`` `Point` is not formattable inside f"..." — write a `to_string() -> str` method on the type and call it in the hole, or bind a `str` first ``.
Route developer output through your host logger (for example the `ink`
package's `Logger::debug(f"...")`).

The accumulator idiom `out = f"{out}{chunk}"` is recognized by the
compiler and appends in place — amortized O(1) instead of copying the
whole prefix per step, linear in the total output. When pieces are
collected across calls (a tokenizer or encoder threading text through
many functions), keep a `[str]` and join once with `str::join`
([packages](packages.md)); the local binding form is the optimized path.
