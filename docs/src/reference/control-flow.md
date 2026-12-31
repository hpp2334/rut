# Control flow and when

The structured statements, the indexed and iterating `for` forms, and
`when` — the one match construct, an exhaustive pattern *expression*.
Branching on a value is `when`: arms are `pattern -> body`, and the
construct is exhaustive.

## Statements

- `if (cond) { .. } else if (..) { .. } else { .. }` — braces required;
  the same spelling is also an expression (see below).
- `while (cond) { .. }`.
- `return expr?;` — `expr` is required unless the function returns
  `nil` (or the body ends in a tail; see below).
- `break` / `continue` exist for loops; there are no labels and no
  `do..while`.

### `if` — statement and expression

The statement form runs its effect. The same spelling is also an
**expression**: wherever an expression goes — a `let` initializer, a
call argument, an operand, a `when` scrutinee — the
construct branches and produces the taken arm's value:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("if");
    let n = 7;
    let label = if (n > 5) { "big" } else { "small" };
    let odd = if (n % 2 == 0) { "no" } else { "yes" };
    log.info(f"{n}: {label}, odd={odd}");
}
```

```text
7: big, odd=yes
```

The laws:

- **Parens are required** — `if (cond)`, never `if cond`. Braces are
  required too, and `else if` chains link arm by arm.
- **Conditions are exact `boolean`** — every `if`, `while`, and C-style
  `for` condition must have type `boolean`; any other concrete type is one
  compile error: ``condition must be `boolean` — found `X`; there is no truthiness coercion``.
- **Arms are blocks, and a block's tail is the arm's value** — the
  expression before the arm's `}`, written without `;`. A block with no
  tail produces `nil`.
- **Producing arms agree on one type** — that shared type is the
  `if`'s; a disagreement is a compile error naming both types. An arm
  that diverges (`return`, `break`, `continue`) contributes no type:
  the completing arm's value is the `if`'s.
- **No `else` types the whole `if` `nil`** — the implicit else arm is
  the `nil` value, so a value-producing then-arm without an `else` is
  an agreement error. The no-`else` form is the statement shape: it
  runs the arm for effect.
- **The `;` decides.** A trailing `;` after the statement form is the
  discard form — whatever the arms produced is nobody's (the
  assignments are the effect). Without the `;`, a trailing `if`
  statement with an `else` reads as the enclosing block's tail — the
  value the block produces.

### Block tails

Every block has a value, and one rule decides it: an expression closed
by `;` is a statement (its value is discarded); an expression followed
immediately by the block's `}` is the block's **tail** — the value the
block produces. (`let` always demands its `;`.) The tail reads the
block's own bindings, and its value moves out before the scope pops.
Statement discard is quiet for ordinary values, with one exception: a
`Future<T>` discarded by an expression statement, a statement-block
tail, or a `when` statement arm is a compile diagnostic:
``discarded `Future<T>` — a cold future runs nothing until it is awaited or launched; `await` it or `launch_future` it, or bind it with `let _ =` to discard it explicitly``.
`let _ =` is the only silent escape (see
[Discarded futures and value-position hints](async.md#discarded-futures-and-value-position-hints)).
A function body's tail is an **implicit return**: the
[definite-return law](functions-closures-generics.md#functions) counts
it, so a function with a result arrow can answer without spelling
`return` — the same law covers lambda block bodies:

```rut
import { Logger } from "ink";

function classify(n: int32) -> string {
    let band = if (n > 90) { "hi" } else if (n > 50) { "mid" } else { "lo" };
    band
}

function fact(n: int32) -> int32 {
    if (n <= 1) {
        1
    } else {
        n * fact(n - 1)
    }
}

offer function main() {
    let log = Logger::new("tails");
    let v = classify(72); let v2 = fact(5); log.info(f"{v} {v2}");
}
```

```text
mid 120
```

The trailing `if` in `fact` is the statement form in tail position: its
producing arms agree on `int32` and the merged value is the body's tail.
Loop bodies produce values the same way, discarded; `when` arm blocks
are value blocks too (see [the laws](#the-laws)).

### Lexical scope

Every brace-delimited block is one lexical scope: it owns the bindings
declared inside it until its `}`, so statements and the tail read them
and they vanish when the block closes. A `let` binds its names **after**
its initializer is checked, and a repeated `let` in the same block may
shadow an earlier local or a parameter — local shadowing is legal, not a
duplicate declaration.

Each `if` arm is its own block scope, a `while` body is its loop-body
scope, and each `when` arm body is a scope of its own. Both `for` forms
put the whole loop in one loop scope — initializer/iterable, condition,
body, and the indexed form's update clause — and the `for-c` induction
variable and the `for..of` loop binding end at the loop's closing `}`:
neither is visible before the loop or after it. Nested loops that reuse a
name shadow the outer binding for the inner loop and restore the outer
binding once it closes:

```rut
for (let i = 0; i < 3; i += 1) {
    for (let i = 0; i < 2; i += 1) { total += 1; }
    total += i * 10;          // the outer `i` is visible again
}
// `i` is not visible here
```

### `for` — two forms

Iterating form — a **sequence** only: `[T]` (arrays and their slice
windows), `map<K, V>` (the entry pair per step), `string` (one-codepoint
`string`s per step), `bytes` (`uint8` per step). Anything else refuses —
`` `for (let .. of ..)` needs a sequence — `X` is not one `` — a user
type drives its own walk through its members (see
[Interfaces and dispatch](interfaces.md)). Both spellings
of this form are one loop: the loop variable is a single binding
reassigned per iteration, and the sequence loops are fused index
walks, never a per-element call:

```rut
for (let x of expr) { .. }         // mutable: the body may assign x
for (const x of expr) { .. }       // `const`: reassigning x is refused
```

The primitive `map<K, V>` is a sequence too: the element is the entry
pair,
so `for (let p of m)` binds `p: (K, V)` and `for (const (k, v) of m)`
destructures the same pair in the header — an unordered hash-table
snapshot taken at loop start (see
[Keyed tables](primitive-types.md#keyed-tables--mapk-v)).

Indexed form — the C shape:

```rut
for (let i = 0; i < n; i += 1) { .. }
```

Both headers declare a **normal binding**, and the binding law gates
them like any `let`: the loop variable is mutable by default, and
spelling `const` opts out — assigning the loop variable — in the body,
or in the indexed form's update clause — is refused on a `const`
header:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("for");
    let total = 0;
    for (let i = 0; i < 5; i += 1) {   // the update clause assigns i
        total += i;
    }
    // for (const i = 0; i < 5; i += 1) { }
    // ERROR: a `const` induction variable is reassigned by the loop — spell `let`
    let rows = [[1, 2], [3, 4]];
    for (let row of rows) {            // the body assigns the element
        row[0] = 99;                       // the write reaches the sequence
    }
    let v = rows[1][0]; log.info(f"total={total} rows[1][0]={v}");
}
```

```text
total=10 rows[1][0]=99
```

## `when`

`when (x) { pattern -> body, ... }` is an **expression**: the first
matching arm's body produces its value. No fallthrough; exactly one arm
runs.

```rut
import { Logger } from "ink";

function describe(n: int32) -> string {
    return when (n) {
        0         -> "zero",
        1, 2, 3   -> "small",   // comma-separated alternatives
        else      -> "big",     // integers aren't enumerable: else REQUIRED
    };
}

offer function main() {
    let log = Logger::new("t");
    let v = describe(0); let v2 = describe(2); let v3 = describe(10); log.info(f"{v} {v2} {v3}");
}
```

```text
zero small big
```

### Patterns

| Pattern | Example |
|---|---|
| enum member (path) | `Light::Green` |
| literal | `0`, `3.5`, `true`, `"text"` |
| negative literal | `-1`, `-1.5` |
| alternatives (comma list) | `1, 2, 3` |
| wildcard `else` / `_` | `else -> ..` |

Ranges, destructuring, binding patterns, and guards (`x if cond`) do
not exist; patterns are enum members, literals, alternatives, and the
wildcards only. A literal pattern — including a negative literal — must
have the scrutinee's type:
`` `when` pattern `P` does not match the scrutinee type `T` `` on a
mismatch. `nil` is not a pattern — it diagnoses
`` `nil` is not a pattern — match `when (v != nil)` / `when (v == nil)` ``;
write the guard instead. An unknown enum member diagnoses
`` `Text` is not a member of ValueKind ``; an unknown single-segment
pattern diagnoses ``unknown pattern `name` ``. Patterns are resolved
before coverage is checked, so an enum member typo reports the unknown
member rather than reporting the real member as uncovered.

### The laws

- **Exhaustiveness is always enforced.** An enum-typed scrutinee must
  cover every member (then `else` is optional) or add `else` — a partial
  `when` diagnoses `` `when` over an enum must be exhaustive — `Member` is not covered and there is no `else` arm ``,
  naming every uncovered member. `boolean` is the other enumerable
  scrutinee: cover both `true` and `false` with no `else`, or add
  `else`/`_`; a missing literal diagnoses
  `` `when` over `boolean` must cover `true` and `false` — `false` is not covered ``.
  Any other scrutinee type (integers, strings, and so on can't be
  enumerated): `else`/`_` is **mandatory**, and its absence diagnoses
  `` `when` over `int32` needs an `else` arm — only enums and `boolean` are enumerable ``.
- **Expression `when` takes its type from its compiled arms.** With an
  expected type from context (a function return type, an annotated
  `let`, a call argument), every arm is checked against it. Without one,
  the first arm fixes the type and every later arm must agree —
  comparisons, calls, enum members, and blocks all work as arms, and a
  disagreement is a compile error naming both types. Block arms are
  value blocks: a block arm's tail is the arm's value, and expression and
  block arms mix freely. A `when` in tail position is the block's tail —
  the implicit return in a function body, just like `if`. Used as a
  statement, the `when`'s value is discarded; block arms written for
  effect stay statement blocks, and the arms need not agree — except
  that a `Future<T>` discarded by a statement arm diagnoses (see
  [Block tails](#block-tails)), with `let _ =` as the explicit escape.
- **Duplicate and unreachable patterns are compile errors.** A repeated
  pattern diagnoses ``duplicate pattern `P` ``. A pattern made
  unreachable by an earlier one — after `else`/`_`, or after earlier
  arms already cover every enum member or both `true` and `false` —
  diagnoses ``unreachable pattern `P` — an earlier pattern already matches it``.
  An exact repeat is reported as the duplicate, not as unreachable.
- Arms use `->`. Expression arms are comma-separated; block arms may
  omit the trailing comma (the corpus writes it).
- **Each arm body is its own scope.** An arm's bindings vanish at the
  arm's end, and an arm-local `let` may shadow an outer name.
- `when` literal patterns match compile-time values, never runtime `==`.

```rut
import { Logger } from "ink";

enum Light { Green, Yellow, Red }

function go() { let log = Logger::new("t"); log.info("go"); }
function brake() { let log = Logger::new("t"); log.info("brake"); }
function stop() { let log = Logger::new("t"); log.info("stop"); }

offer function main() {
    let l = Light::Yellow;
    when (l) {
        Light::Green  -> { go(); },
        Light::Yellow -> { brake(); },
        Light::Red    -> { stop(); },   // every member: else optional
    }
}
```

```text
brake
```

A `boolean`-typed `when` covers both literals without an `else`, and a
tail `when` is the function's implicit return; an unannotated `let`
takes its type from the compiled arms:

```rut
import { Logger } from "ink";

function label(flag: boolean) -> string {
    when (flag) {
        true  -> "yes",
        false -> "no",
    }
}

offer function main() {
    let log = Logger::new("t");
    let n = 3;
    let raw = when (n) { 0 -> n == 0, else -> n > 0 };
    let v = label(true); let v2 = label(false); log.info(f"{v} {v2} {raw}");
}
```

```text
yes no true
```

A `when` is also the idiomatic nullable guard, together with `!= nil`:

```rut
import { Logger } from "ink";

struct Point { public x: int32; public y: int32; }

offer function main() {
    let log = Logger::new("t");
    let p: ?Point = Point { x: 7, y: 0 };
    when (p != nil) {
        true -> { let v = p!.x; log.info(f"{v}"); },
        else -> { /* absent */ },
    }
}
```

```text
7
```
