# Enums

`enum` — simple named symbol sets. This is the entire feature: rut has
**no data-carrying enums**. Heterogeneous data goes through interfaces
(see [Interfaces and dispatch](interfaces.md)); absence goes through
`?T` (see [Builtin generic types](builtin-generic-types.md)).

## Syntax

```text
enum := 'pub'? 'enum' Ident '{' member (',' member)* ','? '}'
member := Ident
```

```rut
use ink::{ Logger };

enum Color { Red, Green, Blue }
enum Direction { Up, Down, Left, Right }

entry fn main() {
    let log = Logger("t");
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
use ink::{ Logger };

enum Light { Red, Yellow, Green }

entry fn main() {
    let log = Logger("t");
    let l = Light::Yellow;
    log.info(f"{l == Light::Yellow}");   // true — members are immortal singleton cells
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
a compile error. See [Control flow and when](control-flow.md).

```rut
use ink::{ Logger };

enum Light { Green, Yellow, Red }

fn go() { let log = Logger("t"); log.info("go"); }
fn brake() { let log = Logger("t"); log.info("brake"); }
fn stop() { let log = Logger("t"); log.info("stop"); }

entry fn main() {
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
use ink::{ Logger };

enum Dial { Low, High }

fn dial_default() -> Dial { return Dial::Low; }

fn dial_flipped(d: Dial) -> Dial {
    return when (d) {
        Dial::Low  -> Dial::High,
        Dial::High -> Dial::Low,
    };
}

entry fn main() {
    let log = Logger("t");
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
  `Self` names the enum only where an enum declares a member — which
  it never does — so the type is spelled `Dial` in helper signatures.
- Visibility is the function's own: `pub fn` exports cross-module,
  plain `fn` is module-private (see
  [Modules and visibility](modules-and-visibility.md)).
- A variant is also a value at `Type::member`; see
  [Functions, closures, and generics](functions-closures-generics.md#member-values).

A `for..of` target is a class or struct whose body marks an `[iterable]`
member; the enum itself never carries one. The marker lives on the
wrapper and emits enum values — `for (let v of c)` rides the same
desugar as any class's (see
[The iteration protocol](interfaces.md)):

```rut
use ink::{ Logger };

enum Light { Green, Yellow, Red }

class LightCycle {
    cur: Light;

    [iterable] fn iterate(self, emit: fn(Light) -> bool) {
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

entry fn main() {
    let log = Logger("t");
    for (let l of LightCycle { cur: Light::Red }) {
        log.info(f"{l}");
    }
}
```

```text
Red
Green
Yellow
```

One limit stays: `[disposal]` is for structs and classes only — the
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
