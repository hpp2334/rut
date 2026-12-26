# Literals and inference

Numeric suffixes, the default-width rule, casts, tuple literals,
string literal forms, and the format-string desugaring.

## Inference and conversions

Inference is bidirectional (literal ↔ expected type). A literal without
context defaults to `i32` (integers) / `f32` (floats) — and **the
default is also a ceiling**: an unsuffixed literal adapts to the
expected type only while it fits that default.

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

Conversions are casts, truncating like C/Rust:

- int→int keeps the target's low bits (signed targets sign-extend);
- float→int truncates toward zero and saturates at the target bounds
  (`NaN` → `0`);
- a conversion never traps (arithmetic still does).

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let cast = 300 as u8;      // 44
    let x = 3;
    let y = 4;
    log.info(f"{cast} {((x * x + y * y) as f64).sqrt()}");
}
```

```text
44 5
```

`as` binds tighter than `*`, is left-associative (`x as u32 as u64`
chains), and its right-hand side is a naming position restricted to the
numeric primitives. There are no implicit numeric conversions at all.

## Arrays and repeats

- `[e1, .., en]` has type `[T]` — pure data whose literal allocates the
  array cell; binding the value shares the cell. It infers `T`
  bidirectionally like any literal; at module scope it is a load-time
  expression when every element is (see
  [Modules and visibility](modules-and-visibility.md)).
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
- **`f#"..."#` is the format string under the same body law**: escapes
  and `{{`/`}}` work exactly as at level 0, literal chunks may span
  lines, and holes stay single-line (a hole spilling past its line is
  a diagnostic — bind the expression to a name first).
- The formatter reprints the literal VERBATIM — the author's hash
  level is spelling, and spelling survives: `r#""#` stays `r#""#` even
  when `r""` would fit. Formatting never re-indents literal content.

## Format literals — `f"..."`

- `{ expr }` splices an expression's value: identifiers, paths, calls,
  arithmetic — any expression *except* nested string literals (bind one
  to a name first). The lexer balances braces to find the closing `}`.
- `{{` and `}}` are literal braces. Escapes work exactly like plain
  strings.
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
| `f32`/`f64` | shortest round-trip decimal (`3.5`, `0.1`, `1e300`) |
| `bool` | `true` / `false` |
| `str` | contents, verbatim |
| enum | member name (`Color::Red` → `"Red"`) |

Everything else — struct values, arrays, `?T`
boxes, `opaque`, tuples — is a **compile error** inside `f"..."`
(preventing accidental implementation-detail printing). Write a
`to_string() -> str` method on your type and call it explicitly, and
route developer output through your host logger (for example the `ink`
package's `Logger::debug(f"...")`).

The accumulator idiom `out = f"{out}{chunk}"` is recognized by the
compiler and appends in place — amortized O(1) instead of copying the
whole prefix per step, linear in the total output. builtin ships no
string-builder struct: when a reusable builder reads better (a tokenizer
or encoder threading text through many calls), reach for the `strbuild`
package's `StringBuilder` ([packages](packages.md)); when an accumulator
binding reads better, the f-string shape IS the optimized path.
