# Templates — f"..." across the boundary

Status: this page specifies a future template surface; it is not yet
wired into the compiler. The format-literal behavior it extends is live
([literals and inference](literals-and-inference.md)).

A format literal normally renders to a `string` at the call site — it
desugars to string construction, and the structure of the interpolated
values is gone. Hosts that need the **structure** — localization,
structured logging, analytics — should not have to re-parse strings.

`Template` is the proposed answer: an engine value type built **only** by
format literals, chosen by expected type.

## One literal, two behaviors

| expected type | behavior |
|---|---|
| `string` | the ordinary desugaring to string building — zero new cost on the hot path, output identical to the plain formatting path |
| `Template` | the literal compiles to a **template construction**: literal chunks and values, not pre-rendered text |

```rut
// Proposed spelling — Template is not yet a declared type.
function work(name: string, n: int32) -> nil {
    let s = f"hi {name}, n={n}";            // string position: rendered text
    let t: Template = f"hi {name}, n={n}";  // Template position: structure
}
```

## The value

A `Template` would carry `{ parts: [string], args: [opaque] }` — the literal
chunks, and the interpolated values boxed with their runtime types through
the erasure box ([opaque — erasure and downcast](opaque.md)).
Construction would be internal: the only way to mint one is a format
literal in a `Template` position.

| API | Meaning |
|---|---|
| `t.string() -> string` | render with rut's own formatting rules — byte-identical to the `string` path |
| `t.parts() -> [string]` | the literal chunks |
| `t.args() -> [opaque]` | the boxed arguments, in order |
| `t.type_id(i) -> uint32` | argument `i`'s runtime type id |

Nothing else. Like `opaque`, a template cannot do anything until someone
renders it: recover an argument with `opaque::downcast::<T>(a)` — `int64`
stays `int64`, so locale decimal separators and number formats are the
renderer's choice, never baked into a pre-rendered string.

## At the boundary

When the surface lands, a `Template` parameter would be just another
crossing type handled by the provider row contract (a value in the
normalized packet), not a host-body registration:

```rut
// app/src/index.rut
export host function label(t: Template) -> nil;

export function checkout(item: string, price: float64, n: int32) -> nil {
    label(f"{item}: {n} x {price}");
}
```

The provider row (`sync_row!(module = "index.rut", label: (Template) -> ())`)
would decode the chunks and typed args from the packet and render per
locale: reorder the placeholders, format `price` with the locale's decimal
separator, pluralize around the `n` arg — `int64`/`float64` arrive as typed
values, so none of that is baked into a pre-rendered string.

## Laws

- The expected type chooses the behavior; a literal never renders
  "twice". The `string` path and `Template.string()` are byte-identical by
  construction.
- Arguments are retained by the template's boxes; a template keeps its
  args alive as any cell does ([the Rc heap](rc-heap.md)).
- A `Template` would be an engine value like any other — usable wherever
  its type crosses a provider row; its transport is the same normalized
  packet and result-block contract as every other crossing value
  ([value boundary](value-boundary.md)).
