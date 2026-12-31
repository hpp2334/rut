# Enums

`enum` — simple named symbol sets. This is the entire feature: rut has
**no data-carrying enums**. Heterogeneous data goes through interfaces
(see [Interfaces and dispatch](interfaces.md)); absence goes through
`?T` (see [Built-in generic types](builtin-generic-types.md)).

## Syntax

```text
enum := 'export'? 'enum' Ident '{' member (',' member)* ','? '}'
member := Ident
```

```rut
import { Logger } from "ink";

enum Color { Red, Green, Blue }
enum Direction { Up, Down, Left, Right }

offer function main() {
    let log = Logger::new("t");
    log.info(f"{Color::Blue} {Direction::Right}");
}
```

```text
Blue Right
```

- An enum is a distinct named type; its members are its values —
  plain symbols, nothing more. There is no integer under a member to
  read, set, or spell.
- No data payloads and no computed members — ever. An enum declares
  **variants only**; a helper is a free function.

## Using members

Members are named through the enum and compare as equal singletons:

```rut
import { Logger } from "ink";

enum Light { Red, Yellow, Green }

offer function main() {
    let log = Logger::new("t");
    let l = Light::Yellow;
    let v = l == Light::Yellow; log.info(f"{v}");   // true — members are immortal singleton cells
}
```

```text
true
```

- An enum value renders as its member name in format strings:
  `f"{Color::Red}"` is `"Red"`.
- Enums are ordinary shared values: binding shares the singleton.

## Exhaustive `when`

`when` over an enum must be **exhaustive**: cover every member (then
`else` is optional) or add an explicit `else` arm — a partial `when` is
a compile error. Enums and `bool` are the only enumerable scrutinee
types; every other type requires `else`. See
[Control flow and when](control-flow.md).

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
        Light::Red    -> { stop(); },   // all members: no else needed
    }
}
```

```text
brake
```

## Helpers are free functions

An enum has no method home: its body is its variant list, full stop. A
helper that would be a method elsewhere is an ordinary free function
over the enum — `dial_default()` here, `dial_flipped(d)` there.

```rut
import { Logger } from "ink";

enum Dial { Low, High }

function dial_default() -> Dial { return Dial::Low; }

function dial_flipped(d: Dial) -> Dial {
    return when (d) {
        Dial::Low  -> Dial::High,
        Dial::High -> Dial::Low,
    };
}

offer function main() {
    let log = Logger::new("t");
    let d = dial_flipped(dial_default());
    log.info(when (d) {
        Dial::Low  -> "low",
        Dial::High -> "high",
    });
}
```

```text
high
```

- A helper is a plain function: `dial_default()`, `dial_flipped(d)`.
  A free function cannot spell `Self`, so the type is spelled `Dial`
  in helper signatures.
- Visibility is the member dial: `public function` exports with the type,
  plain `function` is module-private (see
  [Modules and visibility](modules-and-visibility.md)).
- A variant is also a value at `Type::member`; see
  [Functions, closures, and generics](functions-closures-generics.md#member-values).

A `for..of` target is a sequence — an array of enum values iterates
like any `[T]`; a type's own walk over its enum members is a plain
member the type exposes, emitting the enum values (see
[the sequence law](interfaces.md)):

```rut
import { Logger } from "ink";

enum Light { Green, Yellow, Red }

struct LightCycle {
    cur: Light;

    public function iterate(self, emit: function(Light) -> bool) {
        let cur = self.cur;
        for (let i = 0; i < 3; i += 1) {
            if (!emit(cur)) { return; }
            cur = when (cur) {
                Light::Green  -> Light::Yellow,
                Light::Yellow -> Light::Red,
                Light::Red    -> Light::Green,
            };
        }
    }
}

offer function main() {
    let log = Logger::new("t");
    let cyc = LightCycle { cur: Light::Red };
    cyc.iterate(function(l: Light) -> bool {
        log.info(f"{l}");
        return true;
    });
}
```

```text
Red
Green
Yellow
```

One limit stays: `[disposal]` is for structs only — the
engine disposes a record's cell, and an enum member is immortal.

## Boundaries

- Where another language would use a union of literals
  (`"left" | "right"`), rut uses an enum; where it would use a union of
  *shapes*, rut uses an interface-typed value (see
  [Interfaces and dispatch](interfaces.md)).
- The `|` spelling exists only for bound-only union aliases and
  `requires` bounds (see [Type aliases and union bounds](type-aliases.md))
  — a compile-time admission gate, never a runtime union value.
- There is no enum↔int cast: `as` is the numeric cast only. Enum values
  cross the host boundary as their runtime identity plus the integer
  value.
