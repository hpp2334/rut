# Diagnostics, traces, and symbolication

Errors are values and bugs are traps — either way, the first question is
*where*. The story has two halves: compile-time diagnostics (one model
from the first illegal byte to the last type error) and runtime traces
(shadow-stack captures, lazy symbolication).

## Compile-time diagnostics

One model serves every frontend and checking stage
([The frontend](frontend.md)):

```rust
struct Diag { span: Span, msg: String, file: Option<String> }
```

Byte-offset spans; `file` is the module the span indexes, as the
producer's module name — a package spec (`hello`), a mounted child under
it (`hello/layout`), or a formatter's real path — never a filesystem
path, since loaded pkgs deliberately carry none. `None` means there is no
position to show (a graph-level structural refusal) or the producer did
not attribute a file.

One renderer (`render_diags`) produces the caret form: a primary
`error:` line, the `-->` arrow with the 1-based line and char column,
then the offending source line with carets under the span:

```text
error: cannot reassign `x` — a `const` binding is not reassignable
  --> line 3, column 5
   3 |     x = 2;
     |     ^^^^^
```

The const laws share that form — the field gate's wording names the
owner type and the field:

```text
error: cannot reassign `Counter.step` — a `const` field is not reassignable
  --> line 4, column 9
   4 |         self.step += 1;
     |         ^^^^^^^^^^^^^^
```

That `--> line L, column C` spelling is the file-less fallback (the
single-file lanes). When the diag names a file the arrow spells
`--> <file>:<line>:<col>`: `rut run` labels the graph's root with its
pkg spec (`--> hello:3:5`), and `rut dump` labels a semantic diag's
file `main` (`--> main:3:5`). A file whose text is not loaded renders
the bare arrow (`--> hello`), and a diag with neither a file nor source
text is just the `error:` line. `rut run` renders the whole graph
grouped by file — diags sort by (file, span start), the root labeled
with its spec, each child with `spec/path`, each dep with its own spec —
so output is stable across files and phases. The parser recovers at
statement boundaries and keeps going, so a file yields many diagnostics,
not one. Compilation stops before emission if any diagnostic exists;
there is no warnings-only lane.

A compile trap worth knowing: name-level misses are not all one shape.
A name nothing offers is the bare *unresolved name*; a head that IS
mounted but undeclared by its consumer gets the dedicated diagnostic
naming the mount edge and the fix
([Dependency kinds](dependency-kinds.md)).

The driver's public diagnostic record is `Diag { file: String, start:
u32, end: u32, kind: String, msg: String }` (`Compiled::diags()`);
`render_diags()` produces the caret form against the compile's own
parsed mounted files.

## Runtime traces

### Capture — shadow-stack frames

`StackTrace::capture() -> StackTrace` (a builtin `intrinsic struct`
member — import-gated like every builtin struct:
`import { StackTrace } from "builtin"`) snapshots the guest's shadow
stack:

- the shadow stack has **one frame per active function**: the generated
  code pushes `(fn_id, call_site_id = 0)` on function entry (root and
  leaf included), updates the current frame's `call_site_id` at each
  call site / host crossing (never pushes a second frame), and pops on
  every return, early exit, and fault-cleanup path;
- a capture reads the active frames as `(fn_id, call_site_id)` pairs —
  raw indices, no name lookup and no source access at capture time —
  into a dedicated immutable trace box held behind the intrinsic
  struct's hidden `opaque` slot;
- a terminal wasm trap unwinds without pops: capture reads the header
  before reset, and terminal reset clears the shadow-stack header (it
  never relies on unwound pops);
- the shadow stack is a fixed region below `STATIC_BASE`
  (`SHADOW_STACK_BYTES = 16 KiB`, 1024 × 16-byte frames); overflow is a
  terminal `ShadowStackOverflow` trap via the runtime hook;
- a catchable fault inside cleanup preserves the full trap handle; the
  trace is deterministic.

The result is a snapshot shared by handle, safe to store in error tuples.
It takes no user impls, and a `StackTrace` is not a crossing type — user
code never passes one over the host boundary ([The host
boundary](../core-concepts/host-boundary.md)).

```rut
// builtin/src/stacktrace.rut — the surface (the engine hides the slot)
export intrinsic struct StackTrace {
    public function capture() -> StackTrace;   // the capture entry
    public function len(self) -> i32;          // frame count (innermost first)
    public function name(self, i: i32) -> str; // frame i's function name
    public function line(self, i: i32) -> i32; // call-site line
    public function col(self, i: i32) -> i32;  // call-site column
    public function render(self) -> str;       // the symbolication string
}
```

Out-of-range `i` faults `IndexOutOfBounds` — the index is a bug, not
data.

### The tiers

| tier | cost | when it exists |
|---|---|---|
| `StackTrace` capture | explicit; a depth-proportional header/frame read | opt-in at raise sites — a rich err carries `trace: ?StackTrace` only where the producer decides the cost is worth it |
| `Trap` | automatic at fault/trap | bugs, overflow, `panic`, terminal traps — carries kind + bounded message + source span + frames |
| `?` / err propagation | zero cost — no auto-capture on propagation | always |

Opt-in is the design: the cheap error path stays cheap, and capture is
pay-per-capture.

## Symbolication — lazy, per index

Members symbolicate **on access**, against the static trace metadata the
emitter places in guest static data (`rut-abi::static_data` packs trace
sites and function metadata; custom sections may mirror it only for
external tools — engines never depend on engine custom-section APIs):

- `name(i)` — one lookup of frame *i*'s function name;
- `line(i)` / `col(i)` — one lookup of the call site's `(line, col)`; a
  host crossing's site is the call site in the guest;
- `render()` — the only whole-trace pass, innermost first:

```text
at c_big (app_main:28:13)          # names + positions available
```

There is no eager symbolication and no frames array — a frame array would
mint rut-side data per access and fix the representation into the
surface.

### Restoration paths

A trace is captured against the emitted module's own trace metadata.
Symbolication is therefore **recompilation-based**: the same source
recompiles deterministically to the same trace metadata, so tooling can
render the same frames against a locally rebuilt module.

1. **In-guest (the default).** The emitted static data carries the trace
   metadata and names; every member call symbolicates from it.
2. **Recompile by determinism.** Compilation is deterministic — same
   source + same compiler version ⇒ byte-identical module and metadata
   ([The compiler pipeline](compiler.md)).

Packages are shared as source, so there is no shipped stripped artifact
and no symbol sidecar to distribute ([source packages and the source
zip](source-zip.md)).

## Trap messages

A trap renders as its kind plus message, e.g. `IndexOutOfBounds: index 9,
len 3` or `OutOfFuel: fuel exhausted — the session is reset; start a
fresh run`. Faults and result blocks carry a bounded `TrapPacket`
(`{kind, flags, span_start, span_end, message_len, trace_count}` +
message ≤ 16 KiB truncated on a UTF-8 boundary + up to 64 `{line,col}`
frames; max 16 920 bytes; TRUNCATED flag on truncation) — the same
schema for faults, provider result blocks, and browser fetch errors. The
host's `Trap { kind, message, span_start, span_end, trace, truncated }`
is filled from that packet; `HostEngine::fuel_used()`/`heap_used()`
report budget telemetry ([the execution
engine](../core-concepts/the-engine.md)).

## Where the surfaces live

- `panic(msg)` — the builtin intrinsic that raises (import-gated:
  `import { panic } from "builtin"`); the `[disposal]` marker is the
  cleanup surface ([The Rc heap and destructors](rc-heap.md)).
- `StackTrace::capture()` and the `StackTrace` struct — import-gated
  builtin names: `import { StackTrace } from "builtin"`
  ([builtin and the packages](packages.md)).
- The browser runner surfaces the same data in its envelope: `"trap"`
  beside `"err"` ([the browser wasm engine](browser.md)).
