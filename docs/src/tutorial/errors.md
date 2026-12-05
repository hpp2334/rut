# Errors and optionality

rut has no exceptions you catch. Two
mechanisms cover everything:

- **Absence** is `nil` on a nullable `?T`.
- **Failure** is a value in the second slot of a pair — the `(T, err)`
  answer channel.
- **Bugs** — broken contracts — trap loudly and immediately
  (`panic`, a nil deref, an out-of-bounds index).

The design background lives in
[everything is a value](../core-concepts/everything-is-a-value.md).

## `?T` and `nil`: absence

`?T` is a nil-able cell. A plain `T` always holds a value; `?T` is that
value or `nil`:

```rut
use ink::{ Logger };

struct Node {
    pub value: i32;
    pub left: ?Node;      // one word — recursive shapes are legal
    pub right: ?Node;
}

entry fn main() {
    let log = Logger::new("nodes");
    let n = Node { value: 1, left: nil, right: nil };
    log.info(f"left is nil: {n.left == nil}");
}
```

```text
left is nil: true
```

Lookups answer `?T`: a hit is the value, a miss is `nil`. A nullable
peels ONLY through the postfix assert `e!` — one `?` layer per `!` —
and a `nil` operand **traps** `NilDeref` at the `!`'s own site, so
every trap point is marked in the source (`grep '!'` finds them all).
Reads through a nullable spell it: `p!.x`, `p![i]`, `p!.m()`; guard
first where absence is expected:

```rut
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("optional");
    let scores: map<str, i32> = map<str, i32>{ "rut": 41 };
    let n = 0;
    let hit = scores["rut"];          // ?i32
    if (hit != nil) {
        n = hit! + 1;                 // inside the guard the assert cannot trap
    }
    log.info(f"n={n}");
}
```

```text
n=42
```

`p == nil` compares against the null. There is no flow-typing: inside
a true guard the assert cannot trap, but the compiler does not prove
it — the `!` is the author's mark. Spell the assert to hand the value
to a typed binding when you want a plain `T`:

```rut
let err = map_response(resp, "no such repo or ref", "data.jsdelivr.com");
if (err != nil) {
    let why: str = err!;          // the assert — the plain str behind the nullable
    eprint(why);
    return 1;
}
```

`nil` in an expected-`?T` position just works: `let p: ?Node = nil;`,
or a `left: nil` field in a literal.

## The `(T, err)` answer channel

Functions that can fail return a pair. The convention is uniform:

- **empty err + a value** — success;
- **empty err + `nil`** — a legitimate "not found";
- **non-empty err** — failure.

The simplest err is a `str` message (empty string means success):

```rut
fn hex_dec(s: str) -> (bytes, str) {
    if (s.len() % 2 != 0) {
        return (bytes::zeroed(0), "hex: odd-length input");
    }
    // ... decode ...
    return (out.freeze(), "");
}
```

Nullable halves make both slots explicit — this is the standard
library's own shape, `(?T, ?E)`:

```rut
// json's entry points
fn decode_json<T requires JsonDeserialize>(s: str) -> (?T, ?DecodeJsonError);
fn encode_json<T requires JsonSerialize>(v: T) -> (?str, ?EncodeJsonError);
```

The caller destructures and checks the err half first:

```rut
use json::{ decode_json, JsonI64 };
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("json");
    let (n, e) = decode_json<JsonI64>("42");
    if (e == nil) {
        log.info(f"n={n!.get()}");
    } else {
        let why = e;
        log.info(f"decode failed at {why!.at}");
    }
}
```

```text
n=42
```

Integer arithmetic's checked ladder uses the same idea in miniature:
`x.checked_add(y)` answers `(T, bool)` where `.1` is `false` exactly
when the result escaped the width — see [values and
variables](values-and-variables.md).

## Building an error type

For errors a caller might want to *branch on*, pair a payloadless enum
(the kind) with a fixed-field struct (the details). That is the shape
`json` uses:

```rut
pub enum DecodeErrorKind { Unexpected, Truncated, InvalidUtf8, WrongType, Depth, Trailing }

pub struct DecodeJsonError {
    pub kind: DecodeErrorKind;
    pub at: i64;        // codepoint offset in the input
    pub got: str;       // the offending text
    pub expected: str;  // what the schema asked for here
}
```

The caller picks: branch on `kind`, or just render the fields:

```rut
use json::{ decode_json, JsonI64 };
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("json");
    let (bad, be) = decode_json<JsonI64>("[1,2,3]");
    if (be != nil) {
        let why = be;
        // rejected at 0: got '[', wanted an i64
        log.info(f"rejected at {why!.at}: got '{why!.got}', wanted {why!.expected}");
    }
}
```

```text
rejected at 0: got '[', wanted an i64
```

Enums have no payloads — the struct carries the data. This split keeps
every error a plain value: copy it, store it in a log, put a location
next to it, test it.

## `panic`: for bugs, not for flow

```rut
use core::{ panic };

panic("Rect: negative extents");        // abort with a message
```

Use it when continuing would be a lie: a broken invariant, an
impossible state, a caller error that is a programming mistake. Data
problems — a bad byte in a file, a missing key, a network error — are
*values* and belong in the answer channel, so callers can recover.

There is no built-in `assert`: if a package wants one, it writes the
two-line helper over `panic` and owns it:

```rut
use core::{ panic };

fn assert(c: bool, m: str) { if (!c) { panic(m); } }

assert(total == expected, "checksum");  // abort when the condition is false
```

A trap's message and a stack trace (opt-in via the gated
`capture_stacktrace()` — `use core::{ capture_stacktrace, StackTrace }`)
land in the host's diagnostics — see
[diagnostics, traces, and symbolication](../reference/diagnostics.md).

## Erasure when you truly need it

When a value must cross a boundary that cannot name its type — host
handles, heterogeneous boxes — `opaque(v)` seals it and
`opaque::downcast<T>(o) -> ?T` recovers it (`nil` on a wrong type,
never a trap):

```rut
use ink::{ Logger };

struct Point { pub x: i32; pub y: i32 }

entry fn main() {
    let log = Logger::new("opaque");
    let box1 = opaque(Point { x: 1, y: 2 });
    let p = opaque::downcast<Point>(box1);   // ?Point
    when (p != nil) {
        true -> { log.info(f"point {p!.x} {p!.y}"); },
        else -> { log.info("point: nil"); },
    }
}
```

```text
point 1 2
```

`x is T` probes the box without recovering it. This is rut's only
`any`-shaped value, and it can do nothing until recovered — see
[the reference on opaque](../reference/opaque.md).

## Put it together

```rut
use json::{ decode_json, encode_json, JsonArr, JsonI64 };
use ink::{ Logger };

entry fn main() {
    let log = Logger::new("json");

    // a successful decode: (value, nil)
    let (n, e) = decode_json<JsonI64>("42");
    if (e == nil) {
        log.info(f"n={n!.get()}");
    } else {
        let why = e;
        log.info(f"decode failed at {why!.at}: {why!.expected}");
    }

    // encode answers the same shape: (?str, ?EncodeJsonError) —
    // through the spelled wrapper: a bare [i64] cannot implement it
    let (s, ee) = encode_json(JsonArr<JsonI64>::new([JsonI64::new(1), JsonI64::new(2), JsonI64::new(3)]));
    if (ee == nil) {
        let text = s!;
        log.info(f"s={text}");
    } else {
        log.info("encode failed");
    }

    // a bad decode: the (nil, err) half answers the failure
    let (bad, be) = decode_json<JsonI64>("[1,2,3]");
    if (be == nil) {
        log.info("unexpected success");
    } else {
        let why = be;
        log.info(f"rejected at {why!.at}: got '{why!.got}', wanted {why!.expected}");
    }
}
```

```text
n=42
s=[1,2,3]
rejected at 0: got '[', wanted an i64
```

Next: [modules and packages](modules.md).
