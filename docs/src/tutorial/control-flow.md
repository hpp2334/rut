# Control flow and when

rut has the classic structured statements — `if`/`else`, `while`,
`for` — and exactly one match construct: `when`, an exhaustive pattern
*expression*. The full
rules live in [the reference on control flow](../reference/control-flow.md).

## `if` and `else`

Braces are always required, whatever the body length:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("flow");
    for (let hits of [0, 5, 12]) {
        let first = false;
        let warm = false;
        let hot = false;
        if (hits == 0) {
            first = true;
        } else if (hits < 10) {
            warm = true;
        } else {
            hot = true;
        }
        log.info(f"hits={hits} first={first} warm={warm} hot={hot}");
    }
}
```

```text
hits=0 first=true warm=false hot=false
hits=5 first=false warm=true hot=false
hits=12 first=false warm=false hot=true
```

The condition must be a `boolean` — there is no truthiness coercion, and
no parenthesized-assignment footgun. Any other type diagnoses
``condition must be `boolean` — found `X`; there is no truthiness coercion``.

### `if` is an expression too

The same spelling produces a value wherever an expression goes: each
arm is a block, and the arm's **tail** — the expression before the
arm's `}`, with no `;` — is what the arm yields. The arms must agree on
one type, and that type is the `if`'s:

```rut
import { Logger } from "ink";

function grade(n: int32) -> string {
    let band = if (n > 90) { "hi" } else if (n > 50) { "mid" } else { "lo" };
    band
}

offer function main() {
    let log = Logger::new("if-expr");
    for (let n of [95, 72, 10]) {
        let verdict = if (n > 50) { "pass" } else { "fail" };
        let v = grade(n); log.info(f"{n}: {v}, {verdict}");
    }
}
```

```text
95: hi, pass
72: mid, pass
10: lo, fail
```

No `else` and the whole `if` produces `nil` — that is the statement
form above, running its arm for effect. A trailing `;` after the
statement form discards quietly; without it, a trailing `if` statement
with an `else` at the end of a block IS the block's value. That is the
block tail law — see [`return`](#return) — and `if` in tail position is
where it shines.

## Loops

**`while`** repeats until its condition is false:

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("sieve");
    let i = 2;
    let limit = 12;
    let marks = [0; 16];
    let m = i * i;
    while (m <= limit) {
        marks[m] = 1;
        m += i;
    }
    let v = marks[4]; let v2 = marks[5]; log.info(f"marks[4]={v} marks[5]={v2} stopped at m={m}");
}
```

```text
marks[4]=1 marks[5]=0 stopped at m=14
```

**`for..of`** iterates a sequence: `[T]` (arrays), `map<K, V>`
(yielding the entry pair in unordered hash-table order, as a snapshot
taken at loop start), `string` (yielding one-codepoint `string`s), `bytes`
(yielding `uint8`s). Anything else refuses — a user type drives its own
walk through its members (see
[interfaces](../reference/interfaces.md)):

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("loops");
    let n = 0;
    for (let w of ["rut", "runs", "rut"]) {
        // w is a string
    }
    for (let c of "héllo") {
        n += 1;             // 5 iterations — codepoints, not the 6 bytes
    }
    log.info(f"n={n}");
}
```

```text
n=5
```

The loop variable is a fresh binding each iteration — and a **normal**
one: mutable by default, like any `let` (spell `const` to refuse the
body's reassignment of it).

**Indexed `for`** is the C shape. The header is a normal binding too:
the update clause assigns the counter every iteration, so the header
spells plain `let` — `const` there refuses at parse with
``a `const` induction variable is reassigned by the loop — spell `let` ``.

```rut
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("loops");
    let xs = [3, 1, 4];
    let n = xs.length();
    let total = 0;
    for (let i = 0; i < n; i += 1) {
        total += xs[i];
    }
    log.info(f"total={total}");
}
```

```text
total=8
```

**`break` and `continue`** work in every loop form; there are no labels
and no `do..while`.

## `return`

`return expr;` exits the function. If the function returns nothing, the
arrow is omitted and `return;` (or simply falling off the end) returns:

```rut
import { Logger } from "ink";

function swap(xs: [int32], a: int32, b: int32) {
    let t = xs[a];
    xs[a] = xs[b];
    xs[b] = t;
    // no return — the function's type is nil
}

offer function main() {
    let log = Logger::new("swap");
    let xs = [1, 2, 3];
    swap(xs, 0, 2);
    let v = xs[0]; let v2 = xs[2]; log.info(f"first={v} last={v2}");
}
```

```text
first=3 last=1
```

A function WITH an arrow must produce its value on every path: spell
`return`, or end the body with a **tail** — the last expression,
written without `;`. The tail is the block's value, and a function body's
tail is the implicit return; a body that can still fall off the end
without one diagnoses `missing return`. The two spellings mix freely:

```rut
import { Logger } from "ink";

function plus_one(n: int32) -> int32 {
    n + 1
}

function fact(n: int32) -> int32 {
    if (n <= 1) {
        1
    } else {
        n * fact(n - 1)
    }
}

offer function main() {
    let log = Logger::new("tail");
    let v = plus_one(41); let v2 = fact(5); log.info(f"{v} {v2}");
}
```

```text
42 120
```

The trailing `if` in `fact` is the statement form in tail position —
its arms produce the body's answer. A tail `when` works the same way.
Tails are not special to function bodies: any block's last expression
without `;` is that block's value, which is exactly how the
`if`-as-expression arms above yield theirs.

## `when` — the one match

`when (value) { pattern -> body, ... }` is an expression: the first
matching arm produces the value. No fallthrough — exactly one arm runs.

```rut
import { Logger } from "ink";

function classify(n: int32) -> string {
    return when (n) {
        0       -> "zero",
        1, 2, 3 -> "small",     // comma-separated alternatives
        else    -> "big",       // the wildcard
    };
}

offer function main() {
    let log = Logger::new("when");
    for (let n of [0, 2, 9]) {
        let v = classify(n); log.info(f"{n}: {v}");
    }
}
```

```text
0: zero
2: small
9: big
```

The arm body before the `,` is an expression; arms can also be blocks:

```rut
import { Logger } from "ink";

enum Light { Green, Yellow, Red }

function go()    { Logger::new("light").info("go"); }
function brake() { Logger::new("light").info("brake"); }
function stop()  { Logger::new("light").info("stop"); }

offer function main() {
    let l = Light::Yellow;
    when (l) {
        Light::Green  -> { go(); },
        Light::Yellow -> { brake(); },
        Light::Red    -> { stop(); },
    }
}
```

```text
brake
```

Used as a statement, the `when`'s value is discarded — the block arms
above run for effect. But block arms are value blocks: a block arm's
tail is the arm's value, and expression and block arms mix freely
under the same one-type law (see [below](#one-type-across-the-arms)):

```rut
let w =
    when (x) {
        0 -> 10,
        1 -> { let t = 11; t },
        else -> 12,
    };
```

### Patterns

The patterns are: enum members (`Light::Red`), literals (integers,
floats, `boolean`, `string`, including negative literals such as `-1` and
`-1.5`), comma-separated alternatives, and the wildcards `else` / `_`.
A literal pattern must have the scrutinee's type — a mismatch diagnoses
`` `when` pattern `P` does not match the scrutinee type `T` ``. `nil` is
not a pattern — it diagnoses
`` `nil` is not a pattern — match `when (v != nil)` / `when (v == nil)` ``;
use the guard idiom below. An unknown enum member diagnoses
`` `Text` is not a member of ValueKind ``. There are no ranges, no
destructuring, and no guards — an `if` inside the arm body does that
job. Patterns are resolved before coverage is checked, so a typo in an
enum member reports the unknown member instead of the real variant as
missing.

### Exhaustiveness is enforced

Enums and `boolean` are the only enumerable scrutinee types.

- **Enum scrutinee:** either cover every member or add `else`. A
  partial `when` over an enum diagnoses
  `` `when` over an enum must be exhaustive — `Member` is not covered and there is no `else` arm ``,
  naming every uncovered member — when you add a member later, the
  compiler finds every `when` you must extend.
- **`boolean` scrutinee:** cover both `true` and `false` with no `else`,
  or add `else`/`_`. A missing literal diagnoses
  `` `when` over `boolean` must cover `true` and `false` — `false` is not covered ``.
- **Any other scrutinee:** `else`/`_` is mandatory (integers and strings
  cannot be enumerated); its absence diagnoses
  `` `when` over `int32` needs an `else` arm — only enums and `boolean` are enumerable ``.

```rut
import { Logger } from "ink";

enum Light { Green, Yellow, Red }

function go()    { Logger::new("light").info("go"); }
function brake() { Logger::new("light").info("brake"); }
function stop()  { Logger::new("light").info("stop"); }

function drive(l: Light) {
    when (l) {
        Light::Green  -> { go(); },
        Light::Yellow -> { brake(); },
        Light::Red    -> { stop(); },   // all members: no else needed
    }
}

function describe(n: int32) -> string {
    return when (n) {
        0    -> "zero",
        else -> "not zero",            // integers aren't enumerable: else REQUIRED
    };
}

offer function main() {
    drive(Light::Red);
    let log = Logger::new("light");
    log.info(describe(0));
    log.info(describe(7));
}
```

```text
stop
zero
not zero
```

`when` over a `boolean` reads nicely as a two-arm check — `true` and
`false` are enumerable, so no `else` is needed:

```rut
import { Logger } from "ink";

struct Point { public x: int32; public y: int32 }

offer function main() {
    let log = Logger::new("nullable");
    let p: ?Point = Point { x: 1, y: 2 };
    when (p != nil) {
        true  -> { let v = p!.x; let v2 = p!.y; log.info(f"point {v} {v2}"); },
        false -> { log.info("point: nil"); },
    }
}
```

```text
point 1 2
```

Duplicate patterns diagnose ``duplicate pattern `P` ``. Patterns made
unreachable by an earlier one (after `else`/`_`, or after earlier arms
already cover every enum member or both `true` and `false`) diagnose
``unreachable pattern `P` — an earlier pattern already matches it``.
An exact repeat is reported as the duplicate, not as unreachable.

### One type across the arms

The `when`'s type comes from its compiled arms. When context supplies an
expected type — a function return type, an annotated `let`, a call
argument — every arm is checked against it. Without one, the first arm
fixes the type and every later arm must agree; comparisons, calls, enum
members, and blocks all work as arms. A `when` in tail position is the
block's tail: in a function body it is the implicit return, just like
`if`. Used as a statement, the `when`'s value is discarded and block arms
written for effect stay statement blocks (the arms need not agree).

A `when` that builds a value reads best with a context type — the
function's return type then pins every arm — and a tail `when` answers
without spelling `return`:

```rut
import { Logger } from "ink";

enum Light { Green, Yellow, Red }

function light_for(i: int32) -> Light {
    when (i) {
        0    -> Light::Green,
        1    -> Light::Yellow,
        else -> Light::Red,
    }
}

offer function main() {
    let log = Logger::new("light");
    let raw = when (1) { 0 -> 1 == 0, else -> 1 > 0 };
    let v = light_for(0); let v2 = light_for(1); let v3 = light_for(5); log.info(f"{v} {v2} {v3} {raw}");
}
```

```text
Green Yellow Red true
```

## Put it together

```rut
import { Logger } from "ink";

enum Light { Green, Yellow, Red }

function action(l: Light) -> string {
    return when (l) {
        Light::Green  -> "go",
        Light::Yellow -> "brake",
        Light::Red    -> "stop",
    };
}

function light_for(i: int32) -> Light {
    return when (i) {
        0    -> Light::Green,
        1    -> Light::Yellow,
        else -> Light::Red,
    };
}

function classify(n: int32) -> string {
    return when (n) {
        0       -> "zero",
        1, 2, 3 -> "small",
        else    -> "big",
    };
}

offer function main() {
    let log = Logger::new("lights");

    for (let n of [0, 2, 9]) {
        let v = classify(n); log.info(f"{n}: {v}");
    }

    let i = 0;
    while (i < 3) {
        log.info(action(light_for(i)));
        i += 1;
    }
}
```

```text
0: zero
2: small
9: big
go
brake
stop
```

Next: [functions, closures, and generics](functions.md).
