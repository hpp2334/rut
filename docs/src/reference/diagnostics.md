# Diagnostics, traces, and symbolication

Errors are values and bugs are traps — either way, the first question is
*where*. The story has two halves: compile-time diagnostics (one model
from the first illegal byte to the last type error) and runtime traces
(raw captures, lazy symbolication).

## Compile-time diagnostics

One model serves every frontend and checking stage
([The frontend](frontend.md)):

```rust
struct Diag { span: Span, msg: String, file: Option<String> }
```

Byte-offset spans; `file` is the module the span indexes, as the
producer's module name — a pkg spec (`hello`), a mounted child under it
(`hello/layout`), or a formatter's real path — never a filesystem path,
since loaded pkgs deliberately carry none. `None` means there is no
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
with its spec, each child with `spec/path`, each dep with its own spec
— so output is stable across files and phases. The parser recovers at
statement boundaries and keeps going, so a file yields many diagnostics,
not one. Compilation stops before IR if any diagnostic exists; there is
no warnings-only lane.

A compile trap worth knowing: name-level misses are not all one shape.
A name nothing offers is the bare *unresolved name*; a head that IS
mounted but undeclared by its consumer gets the dedicated diagnostic
naming the mount edge and the fix
([Dependency kinds](dependency-kinds.md)).

## Runtime traces

### Capture — raw pcs, nothing else

`StackTrace::capture() -> StackTrace` (a builtin `intrinsic struct`
member — import-gated like every builtin struct:
`import { StackTrace } from "builtin"`) walks the VM's one call stack and stores
raw frames:

- the active frame innermost, then every frame outward — rut frames and
  host crossings interleaved — as `(func, call-site pc)` pairs, a host
  crossing storing `(func, 0)` (a crossing has no pc) — about 8 bytes
  per frame;
- **no name lookup, no source access, no symbolication at capture** —
  capture is cheap enough for any error path;
- a rut frame below another rut frame is suspended at a call, so
  symbolication backs one op to the call site; the rut frame a host
  crossing rides is pinned at the call site already — the caller's pc
  stays at the host op for the dispatch;
- target-independent by construction — the same walk runs on wasm.

The result lives behind the intrinsic struct's hidden `opaque` slot
(field 0, synthesized by the compiler) holding a
dedicated immutable trace box: a snapshot, shared
by handle, safe to store in error tuples. It takes no user impls, and a
`StackTrace` is not a crossing type — **user code never passes one over
the host boundary** ([The host boundary](../core-concepts/host-boundary.md)).

```rut
// builtin/src/stacktrace.rut — the surface (the engine hides the slot)
export intrinsic struct StackTrace {
    public function capture() -> StackTrace;   // the capture entry
    public function len(self) -> i32;          // frame count (innermost first)
    public function name(self, i: i32) -> str; // frame i's function name
    public function line(self, i: i32) -> i32; // call-site line (0 when stripped)
    public function col(self, i: i32) -> i32;  // call-site column (0 when stripped)
    public function render(self) -> str;       // the symbolication string
}
```

Out-of-range `i` traps `IndexOutOfBounds` — the index is a bug, not data.

### The tiers

| tier | cost | when it exists |
|---|---|---|
| `StackTrace` capture | explicit; a depth-proportional frame walk (~30 ns base + ~0.2 ns/frame) | opt-in at raise sites — a rich err carries `trace: ?StackTrace` only where the producer decides the cost is worth it |
| `Trap` | automatic at trap unwind | bugs, overflow, `panic` — the loud channel carries `kind` + message |
| `?` / err propagation | zero cost — no auto-capture on propagation | always |

Opt-in is the design: the cheap error path stays cheap, and capture is
pay-per-capture.

## Symbolication — lazy, per index

Members symbolicate **on access**, against the loaded program:

- `name(i)` — one label read of frame *i*'s `Func::name()`: a rut row's
  `FuncCode.name`, a host crossing's display-only `HostFuncCode.label`
  derived from the compiler `HostKey` (e.g. `pkg:net:connect`,
  `builtin:trace_len`) — never a registration or lookup key.
- `line(i)` / `col(i)` — one direct read of the function's position table
  (pc → `(line, col)`, parallel to the pc → byte-offset span table;
  [Typed bytecode](typed-bytecode.md)); a host crossing answers `0` / `0`
  — it has no rut position.
- `render()` — the only whole-trace pass, innermost first:

```text
at c_big (app_main:28:13)          # names + positions available
at pkg:net:connect (<host>)        # a host crossing: its display label
                                   # (from HostKey), no rut position
at c_big (app_main #3 @ pc 25)      # stripped: pc-only degradation
```

There is no eager symbolication and no frames array — a frame array would
mint rut-side data per access and fix the representation into the
surface.

### Restoration paths

A trace is captured against the loaded program's own names and position
tables. Symbolication is therefore **recompilation-based**: if a program
value was built without names or positions, the same source recompiles
deterministically to the same pcs, and the trace renders against the
rebuilt program.

1. **In-VM (the default).** The loaded program carries its function
   labels and position tables; every member call symbolicates from them.
2. **Recompile by determinism.** Serialization is deterministic — same
   source + same compiler version ⇒ byte-identical program ⇒ identical
   pcs — so tooling can symbolicate a captured trace against a locally
   rebuilt program ([The compiler pipeline](compiler.md)).

A trace without names still *works*: it degrades to the pc-only render
form above, and stays restorable by recompiling. Packages are shared as
source, so there is no shipped stripped artifact and no symbol sidecar to
distribute ([source packages and the source zip](source-zip.md)).

## Trap messages

A trap renders as its kind plus message, e.g. `IndexOutOfBounds: index 9,
len 3`, `OutOfFuel: fuel exhausted — the frame is parked; add fuel and
resume()`. Traps do not carry captures — the trace surface is the opt-in
rut-side snapshot — but the host that receives `Err(Trap)` gets the kind,
the message, and (via `vm.fuel_used()`, `heap_usage()`) the budget context
([VM core](vm-core.md)).

## Where the surfaces live

- `panic(msg)` — the builtin intrinsic that raises (import-gated:
  `import { panic } from "builtin"`);
  the `[disposal]` marker is the cleanup surface
  ([The Rc heap and destructors](rc-heap.md)).
- `StackTrace::capture()` and the `StackTrace` struct — import-gated
  builtin names: `import { StackTrace } from "builtin"`
  ([builtin and the
  packages](packages.md)).
- The web runner surfaces the same data in its envelope: `"trap"` beside
  `"err"` ([Loading and the embed loop](loading.md)).
