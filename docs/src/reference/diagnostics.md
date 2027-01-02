# Diagnostics, traces, and symbolication

Errors are values and bugs are traps — either way, the first question is
*where*. The story has two halves: compile-time diagnostics (one model
from the first illegal byte to the last type error) and runtime traces
(shadow-stack captures, lazy symbolication).

## Compile-time diagnostics

One model serves every frontend and checking stage
([The frontend](frontend.md)):

```rust
struct Diag { span: Span, message: String, file: Option<String> }
```

Byte-offset spans index the raw source text exactly as loaded (one leading
BOM is skipped as scan trivia; `\n`, `\r\n`, and lone `\r` are logical
line breaks in place); `file` is the label the producer gives the source the
span indexes — never a filesystem path inside a loaded package. The labels:

- **`rut run`, the driver, and the browser compile** use the session's
  package label: a package's bare name while that name is unique in the
  session, its package key otherwise. A root module file carries that
  label (`hello`); a child module file carries `label/<module-name>`
  (`hello/layout`, `hello/a/b` for `src/a/b.rut`). Each mounted dependency
  is labeled by its own package label. Graph-level refusals with no file
  are file-less (`None`; the public driver `Diag.file` spells `""`).
- **`rut fmt` and `rut dump`** label the real input path (for dump, both
  parse and compile diagnostics point at the input path's line and
  column).
- **Manifest errors** carry their own contract — see
  [Manifest diagnostics](#manifest-diagnostics) below.

A file whose text is not loaded renders position-only (the arrow, no
snippet/caret); a file-less diag rendered against a source spells the
fallback `--> line L, column C`, and a diag with neither a file nor source
text is just the `error:` line.

### The one caret renderer

One renderer (`render_diags` / `render_diags_grouped`) produces the caret
form: a primary `error:` line, a `-->` arrow with the 1-based line and
1-based char column, then the offending source line with carets under the
span:

```text
error: return type mismatch: `int32` expected, `string` returned
  --> app:1:31
   1 | function f() -> int32 { return "oops"; }
     |                               ^^^^^^
```

`render_diags_grouped` sorts by `(file, span start, span hi, message)`, groups
by file, and dedups exact `(file, span, message)` rows, so multi-file output is
stable across files and phases.

The const laws use the same form — the field gate's wording names the
owner type and the field:

```text
error: cannot reassign `Counter.step` — a `const` field is not reassignable
  --> hello:4:9
   4 |         self.step += 1;
     |         ^^^^^^^^^^^^^^
```

Rendering is bounded by one set of constants in `rut_ast::lexer::diag`:

- `DIAG_MAX = 32` — one `DiagBudget` per document (the lex rows and the
  parse rows push into the same budget; a compile folds its packages'
  panels through `Doc::canonical_panel`) keeps at most 32 rows; the
  first `nesting too deep` row is kept past the cap (it evicts the last
  retained row). When rows are dropped, exactly one summary row
  `too many errors — stopped after 32; further errors suppressed` is
  appended and rendered last as `error: …` with no arrow or snippet.
- `DIAG_SNIPPET_COLUMNS = 160` — a long source line renders a 160-column
  window around the span, with `…` edge markers; the caret run clamps to
  the window.
- `DIAG_MSG_MAX_CHARS = 200` — messages truncate at 200 characters with
  `…`.
- `DIAG_RENDER_MAX_BYTES = 64 KiB` — total rendered output is capped,
  with a `… output truncated` marker on overflow.
- `DIAG_TAB_WIDTH = 4` — tabs expand to 4-column stops in both the
  snippet and the caret line.

Control characters are escaped in messages and snippets (single-line
spellings such as `\n`, `\t`, `\u{7}`, `\u{1b}`) and a U+FEFF BOM is
rendered escaped (`\u{feff}`), never echoed raw. Columns and line starts
are computed against the raw source text through a per-source line table
(one leading BOM is skipped as scan trivia but stays in place in the raw
text). The parser recovers at statement boundaries and keeps going, so a
file yields many diagnostics, not one (up to the budget); an unclosed `{`
is one opener-anchored diagnostic (``unclosed `{` — expected `}` before
end of file``), not a cascade or a silent closer. Compilation stops before
emission if any diagnostic exists; there is no warnings-only lane.

A compile trap worth knowing: name-level misses are not all one shape.
A name nothing offers is the bare *unresolved name*; a head that IS
mounted but undeclared by its consumer gets the dedicated diagnostic
naming the manifest edge and the fix ([Dependency kinds](dependency-kinds.md)).

### Messages and suggestions

Every diagnostic is a human-readable sentence that names the user's
construct in rut spelling: type names come from the one label law, paths
are `module:line:column`, and no message renders an internal handle, id,
shape debug or arena/handle detail (`TypeId(`, `Shape {`, `nodes:`,
`len:`, `arena`, `stale handle`, `body@`, `node@`, `LocalBody`, `LocalTy`,
internal codes). Provider shapes format through `rut_abi::shape::Shape`'s
`Display` door (`int32`, `opaque`, `?T`, `Future<T>`, tuples as
`(a, b)`, arrays as `[T]`, maps as `map<K, V>`), never raw `Debug`.

The message families name the construct and the fix:

- Assignments, returns and initializers name both types:
  `return type mismatch: \`int32\` expected, \`string\` returned`.
- Arithmetic and bitwise operators use the width sentence only for numeric
  primitives of different widths: ``operands must have equal width: `uint8`
  vs `uint16` — convert first``. Non-numbers say `arithmetic needs numbers —
  found \`boolean\`` (`%` and bitwise rows name the operator and both
  operands).
- Comparisons diagnose a type mismatch naming both operands: ``cannot
  compare `bytes` with `string` — operands must have the same type``; a
  comparison with `nil` against a non-nullable says `` `nil` compares only
  with a nullable — `int32` is not `?T` ``; mixed `?T`/`T` equality names the
  mixed optional rule (`mixed optional compare — spell \`p! == t\` or
  compare the optional with \`nil\``). A `Future` operand gets the
  missing-await/launch wording, never width advice.
- A format-string interpolation reference that cannot format its value
  says `` `Point` is not formattable inside f"..." — write a
  `to_string() -> string` method on the type and call it in the interpolation,
  or bind a `string` first `` — never a nonexistent API. A `Future<T>`
  reference gets the shared cold-future `await`/`launch_future` hint
  instead.
- A non-quote invalid format-string interpolation is one parser diagnostic
  at the offending token/opener: `an interpolation needs a reference` (empty
  or trivia-only `{}`), `an interpolation holds one reference — write
  {name}` (a non-reference token: a call, field, index, literal, operator,
  a reserved name (`Self` included), or a trailing token), or
  `expected '}' to close interpolation` (at the opening `{`). The failed
  interpolation keeps an `InterpolationExpr` with an
  `InterpolationRef::Error` target, and the following statements parse
  clean — never a second lexer row or an end-of-file cascade. A `"` inside
  an interpolation is not tokenized as a nested string: it closes the
  interpolation window at `{` and the enclosing format body resumes on that
  quote, so the parser first reports the missing `}`; at level 0 (or on a
  full hash delimiter) the format closes there and the root-level remainder
  may add cascade rows.
- Integer literals are judged against the expected target type: a fitting
  value names that type's suffix (`integer literal 4294967295 exceeds the
  \`int32\` default — add an explicit suffix like \`uint32\``; a float position
  suggests `.0`), and a value outside the target is `integer literal -5
  does not fit \`uint32\`` at the literal, never a runtime trap.
- Runtime text uses the same spelling: `Weak::new(3)` traps
  ``Weak::new needs a reference type — `int32` is not one`` (a nil handle
  with no cell to watch says `Weak::new: nil has no cell to watch`; a bad
  handle says `Weak::new: invalid value handle`), and strict decoding says
  `invalid UTF-8 at octet 1` (0-based first offending octet).

A suggestion may name only a construct that exists: an API actually
present, an import line for a name actually exported by the named
module/package and not already bound or imported in the current file, a
member/field that exists on the receiver type, or a type suffix that fits
the expected target. Hints are computed from the same
resolution/export/binding facts as the check; a hint is omitted rather
than guessed. An already-bound name is reported as already bound, a
private row as private/not exported, and an unknown enum member as not a
member of that enum — never as an import suggestion.

### Manifest diagnostics

Manifests and locks parse through one located JSONC grammar (comments and
trailing commas are legal; `{,}`, `[,]` and double commas refuse). A
manifest error is a located record `ManifestError { path, line, column,
message }` with one rendering shape:

- **Syntax and duplicate-key errors** carry the manifest path, a 1-based
  line, and a 1-based column computed over the original bytes (CRLF,
  comments, and BOMs included): `app/rut.jsonc:4:1: EOF while parsing an
  object`, `app/rut.jsonc:5:5: duplicate key \`corelib\` in deps`. The
  unnamed in-memory door prints `line:column: message` without a path.
- **Value-law errors** are path-targeted under the manifest path:
  `app/rut.jsonc: manifest: unknown key 'whatever'`,
  `app/rut.jsonc: deps.gen: unknown key 'feats'`,
  `app/rut.jsonc: version: expected a string, found 12`. The path is the
  relative path the load lane spells for the manifest; `rut run` and
  `rut pack` both report the same path and exit `2` (the CLI exit table
  is in [the CLI](cli.md)).

A manifest that is not valid UTF-8 is refused at read time naming the
path.

### Driver diagnostics

The driver's public diagnostic record (`CompiledRun::diags()`) is:

```rust
struct Diag { file: String, start: u32, end: u32, kind: String, message: String }
```

`file` is the label above (`""` for a file-less/graph-level or emit
refusal), `start`/`end` are byte offsets into that file's raw source text,
`kind` is `"error"` (or `"emit"` for an emission-failure record), and
`message` is the rendered sentence. `CompiledRun::render_diags()` runs the one
caret renderer against the driver's own loaded source map (the compile
itself returns structured diagnostics only).
`CompiledRun::render_trap(&Trap)` renders a runtime trap block against the
same loaded sources.

## Runtime traces

### Capture — shadow-stack frames

`StackTrace::capture() -> StackTrace` (a builtin `intrinsic struct`
member — import-gated like every builtin struct:
`import { StackTrace } from "builtin"`) snapshots the guest's shadow
stack:

- the shadow stack has **one frame per active function**: the generated
  code pushes `(fn_id, call_site_id = 0)` on every body entry (root and
  leaf, including async poll functions and release thunks), updates the
  current frame's `call_site_id` at each call site / host crossing
  (never pushes a second frame), and pops on every return, early exit,
  and fault-cleanup path;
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
    public function length(self) -> int32;       // frame count (innermost first)
    public function name(self, i: int32) -> string; // frame i's function name
    public function line(self, i: int32) -> int32; // call-site line
    public function column(self, i: int32) -> int32; // call-site column
    public function render(self) -> string;       // the symbolication string
}
```

Out-of-range `i` faults `IndexOutOfBounds` (`StackTrace index out of
range`) — the index is a bug, not data.

### The tiers

| tier | cost | when it exists |
|---|---|---|
| `StackTrace` capture | explicit; a depth-proportional header/frame read | opt-in at raise sites — a rich err carries `trace: ?StackTrace` only where the producer decides the cost is worth it |
| `Trap` | automatic at fault/trap | bugs, overflow, `panic`, terminal traps — carries `kind`, bounded `message`, optional primary `site: Option<TrapSite { module, span_start, span_end, line, column }>` (omitted when no source site was recorded), up to 64 `frames: Vec<TrapFrame { module, line, column }>`, and `truncated` |
| `?` / err propagation | zero cost — no auto-capture on propagation | always |

Opt-in is the design: the cheap error path stays cheap, and capture is
pay-per-capture.

## Symbolication — lazy, per index

Members symbolicate **on access**, against the static trace metadata the
emitter places in guest static data (`rut-abi::static_data` packs trace
sites and function metadata, including each function's module path;
custom sections may mirror it only for external tools — engines never
depend on engine custom-section APIs):

- `name(i)` — one lookup of frame *i*'s function name;
- `line(i)` / `column(i)` — one lookup of the call site's `(line, column)`; a
  host crossing's site is the call site in the guest;
- `render()` — the only whole-trace pass, innermost first:

```text
at c_big (app_main:28:13)
```

The parenthesized program name is the program's own static-data name
(`app_main` for the root package); when a frame has no recorded position,
`render()` degrades to `at name (program #<fn_id> @ site
<call_site_id>)` instead of inventing line/column numbers.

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

## Trap rendering

A trap renders as a block. The first line is always
`trap: Kind — message`. When the trap carries a primary site the next line
is `  --> module:line:column`; when that module's source is loaded and the
line exists in it, the block continues with a blank gutter line, the
source line, and a single `^` caret at the column (not a span-width run).
Then one `  at module:line:column` line per frame. Unknown or missing modules
render their label as `?`; a site with no line (`line == 0`) or an
unloaded module renders the arrow only (no snippet/caret); the site and
frames are never dropped silently. A trap with no site renders just the
first line plus its frames. For example:

```text
trap: NilDeref — nil dereference
  --> pkg:3:13
   |
 3 |     let y = x!;
   |             ^
  at pkg:3:13
```

`rut run` prints this block to stderr on a trap and exits `1` (the exit
table is in [the CLI](cli.md)); `CompiledRun::render_trap(&Trap)` is the
driver door that renders it against the compile's loaded sources.

Every trap — compiler `panic`/fault, runtime helper fault, catchable or
terminal — records its primary source site and call stack when the
runtime supplies them. The compiler emits
`rut_runtime_site_set(span_start, span_end, trace_meta)` at expression
guard sites (deduped while the site is unchanged); the runtime holds one
trap-site register `(module_path, span_start, span_end, line, column)` that
runtime helper faults read, and compiler faults carry the guard span plus
trace metadata. Every frame resolves `(module, line, column)` from the static
trace tables. A trap with no recorded site (for example a host-side policy
failure) still renders its `trap: Kind — message` line.

Faults and result blocks carry a bounded v2 `TrapPacket`: a 48-byte
little-endian header `{kind, flags, site_present, site_module,
site_span_start, site_span_end, site_line, site_column, message_len,
module_count, module_bytes_len, frame_count}`, then the module table
`[{off, len}]`, the module UTF-8 bytes (≤ 512 B per path, up to 65 module
rows — the primary site plus 64 frames), the message (≤ 16 KiB, truncated
on a UTF-8 boundary), and frames `[{module_idx, line, column}]` (≤ 64; keep
the first, drop trailing with the truncation flag). `flags` bit 0 is
`TRUNCATED`; the packet is bounded to 64 KiB (maximum encoded size 51 000
bytes) and malformed lengths are rejected. Faults, provider result blocks,
and browser fetch errors share this one schema; no source text or
function-name pool rides in it. The host's `Trap` is filled from that
packet (`kind`, `message`, `site`, `frames`, `truncated`). Bounds faults
include the failing index or range and the length in the message; length
faults include the operation and the negative value.
`HostEngine::fuel_used()` / `heap_used()` report budget telemetry
([the execution engine](../core-concepts/the-engine.md)).

The browser engine's JSON envelope does not carry the rendered block: its
`"trap"` field is the trap kind's name string only (for example
`"NilDeref"`, `"OutOfFuel"`, `"UnwakeablePending"`, `"NotRunnable"`), with
no message, site, or frames ([the browser wasm engine](browser.md)).

## Where the surfaces live

- `panic(message)` — the builtin intrinsic that raises (import-gated:
  `import { panic } from "builtin"`); cells tear down inline at refcount
  zero ([The Rc heap](rc-heap.md)).
- `StackTrace::capture()` and the `StackTrace` struct — import-gated
  builtin names: `import { StackTrace } from "builtin"`
  ([builtin and the packages](packages.md)).
- The driver/CLI trap surface is `CompiledRun::render_trap(&Trap)`; the
  browser runner surfaces the trap kind name in its envelope's `"trap"`
  field beside `"err"` ([the browser wasm engine](browser.md)).
