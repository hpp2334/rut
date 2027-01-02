# AGENTS.md — notes for coding agents working in this repo

## Lint gate: warnings are errors; keep clippy and fmt green

The workspace denies every warn-level rustc/clippy/rustdoc lint
(`[workspace.lints] warnings = "deny"` in the root `Cargo.toml`,
reaching all members through `[lints] workspace = true`) — the local
gates are `cargo fmt --all --check`, `cargo clippy --workspace
--all-targets`, clippy on the wasm32 target, and
`RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` (rustdoc
warnings are denied through the same `[lints]` table, and the command
carries `-D warnings` itself, so a toolchain change cannot turn the
lane green with warnings). There is no CI; the deny-by-default
workspace lints make any of these fail loudly on drift. Tests are not
a blanket gate: run only tests directly related to the change when
needed (`cargo nextest run -p <crate> [--test <suite>]`), never the
full workspace test suite. Practical consequences:

- A new warning anywhere in a member crate fails the build — fix the
  cause; if a lint is genuinely wrong for a site, a scoped
  `#[allow(...)]` with a one-line reason is the house style (grep for
  existing examples before inventing wording).

## Precision: no defensive programming; invariants fail loudly

The code is exact first: **no defensive programming anywhere**. Do not
add guards, fallback branches, default values, clamping, lossy
conversions, retries, catch-all arms, or compatibility shims to keep a
broken state from crashing. If an invariant cannot hold, the code is
wrong — panic immediately with a clear message so the bug is found;
crashing is the intended behavior for an internal contract violation,
never a workaround.

Two error classes, never mixed:

- **Invalid user/program input** (bad source bytes, malformed syntax,
  invalid manifest row, bad wire bytes): a typed diagnostic/refusal at
  the boundary. Recovery is deliberate grammar recovery, not a
  fallback for internal state.
- **Internal invariant violation** (impossible state, inconsistent
  span/frame/table/owner, failed parse of already-validated data,
  unreachable enum arm, missing parent frame, broken handle/arena
  relation): an internal invariant assertion (`debug_assert!`/
  `debug_assert_eq!`/`debug_assert_ne!`) at the point it is detected —
  they panic loudly in debug/test lanes with zero release cost — or
  `unreachable!` for a type-impossible enum arm. Do not catch it, do
  not turn it into `None`, an empty result, a clamped value, or a
  silent skip.

Assertions are part of the code contract, not decoration:

- State the **semantic invariants** at transitions and boundaries:
  frame/owner/context relations, spans within source and on char
  boundaries with `lo <= hi`, token streams ordered/non-overlapping
  and ending in `[len, len]` `Eof`, line tables strictly increasing
  and anchored at `0`, token spans ending at the cursor, diagnostic
  spans covering what was consumed, parser depth accounting matching
  active frames, AST node/handle kind agreement, parent/child span
  containment, index/binding/scope relations, etc. Checking only
  `pos <= len` is never enough.
- Internal invariant assertions use `debug_assert!`/`debug_assert_eq!`/
  `debug_assert_ne!` (debug/test panic, zero release cost for per-token
  checks). Everything purely internal — cursor bounds, char boundaries,
  no-line-break scans, frame/owner/hash/brace relations, token/comment/
  line-table invariants, scanner preconditions, interpolation closing
  invariants, and whole-table/stream audits — is a `debug_assert!`.
  `assert!`/`panic!` stay only for genuinely release-required boundary/
  safety contracts (for example an input or size boundary types cannot
  exclude, such as an offset overflow beyond the span `u32` range)
  where release must not proceed. Prefer a condition that catches the
  bug over a defensive branch that keeps going, and never use a
  defensive fallback, default, clamp, or silent skip to mask an
  invariant.
- Make impossible states unrepresentable by types (private cursor
  position with controlled `skip`/`skip_inline`, explicit EOF values
  instead of sentinel bytes, typed context structs instead of one
  untyped bag) so fewer assertions are needed; for what remains, assert.
- Forbidden shapes as “safety”: `get(...).unwrap_or(0)`/`.unwrap_or(&0)`
  on a required read, `if let Some(...)` silently dropping a required
  owner/parent/result, `from_utf8_lossy` on data known to be UTF-8
  `&str`, `saturating_sub`/`wrapping_*` hiding an underflow/overflow
  invariant (the house shape for a guarded subtraction is
  `DepthBudget::total` (`parser/depth_budget.rs`): assert the bound,
  then plain `-`),
  `unwrap_or_default`/empty collection on a broken lookup,
  index clamping, defaulted enum fallbacks, or a `_ =>` arm masking a
  new variant. `Option`/`Result` is for a genuine domain absence/
  failure, never to make an impossible case compile. If a value must
  exist, return it or panic with context — do not return `Option` and
  let callers paper over it.
- Do not keep validation of already-validated internal state “just in
  case”; validate once at the boundary, then trust and assert the
  contract. A defensive branch that cannot be reached is noise and
  can hide the real bug when it becomes reachable.

## Coding rules: read the coding-rule skill before writing or reviewing code

Any source edit, new type, module cut, constructor, field, table, door, or
review starts by reading `.opencode/skills/coding-rule/SKILL.md`. The core,
in one breath: **construction scope** — a value built by more than one
statement is built in the scope of its own binding (a block or a named
function), so a body reads one step per named value; **ownership** — an
artifact holds exactly what its construction produced (no lazy cell, no
placeholder field) and a derived pass is stored in the consumer's record that
asks for it (the LSP's per-file record, never a `OnceCell` inside
`Doc`/`Ast`); **organize by owner, not by action** — a module is an owner (a
type with its doors), never a pass or a bag of free functions
(the shape rut-ast's retired `names.rs`/`bindings.rs` had);
**the struct is the subject** — an owner that drives a process (the `Parser`,
a tree walk) owns its verbs: a caller addresses the instance
(`Parser::new(..).parse()`, `p.at_decl_head()`), never a free function that
drives it; **single source of truth** — a fact has one home (one field, one
function, one table) and everything else reads it, is handed it, or is a
consumer's record rebuilt when it changes ("keep in sync" is a violation,
never a note; the one-spelling law, no-mirrors and the one-way interner law
below are its homes); **asserted invariants** — in the core modules (ast,
abi, compiler, runtime, …) a relation the types cannot carry (bounds,
ordering, ownership, loop progress) is stated where it can break as a
`debug_assert!` whose message is the invariant in words (the lexer is the
reference). **an owner's state is private** — a field of an owner (the
`Parser`, an actor, a capsule) is private and its readers ask a door that
carries the relation; a `pub(crate)` field is dispersion — every reader
re-derives the relation and the invariant loses its home (cohesion and
convergence). Forbidden shapes and tells are in the skill; "Precision" above is
the companion law on defensive code. All are review-enforced — a reviewer
names the shape the law asks for.

## Toolchain: stable `1.100.0` + wasm targets + preflight

The workspace toolchain is **stable `1.100.0`** (`rust-toolchain.toml`,
`channel = "1.100.0"`); nightly is not required by any crate. The fixed
wasm targets are `wasm32-unknown-unknown` (guest/engine/compiler wasm
builds and wasm32 clippy) and `wasm32-wasip3` (WASI 0.3 component provider
artifacts). `scripts/preflight-toolchains.sh` verifies/installs the pinned
stable toolchain, both targets, the exact locked helper crates the
runtime/provider lane uses (`wat = "=1.240.0"`, `wasmparser =
"=0.240.0"`, `wasm-encoder = "=0.240.0"` in `Cargo.lock`), and sccache,
the workspace's `rustc-wrapper`
(`.cargo/config.toml` names it, and caps a plain build at half the
dev box's threads through `[build] jobs` — an explicit `--jobs` or
`CARGO_BUILD_JOBS` always overrides the cap, which is how
`batch-plan-impl` hands a session its per-wave share and how CI names
its runner's budget); there
is **no `wasm-tools` CLI** dependency. Preview1 is not a target of the workspace.
Exact build flags live in `scripts/wasm-flags.env`:
RUNTIME flags (import-memory/no-entry, stack-first, guard transform),
GUEST flags (import-memory/no-entry, may only re-export imported memory),
and `web-wasm` PROVIDER MODULE flags (core module: own exported `memory`,
max 32768 pages, no import-memory) — never share runtime/guest
import-memory flags with providers.
WASI component provider artifacts use a distinct `wasm32-wasip3`
component recipe (`cargo build --release --locked --target wasm32-wasip3`
with deterministic remap/strip flags; no `--no-entry`/`--export-memory`/
`target-cpu=mvp` core flags) and are validated by the component provider
validator, never the core-module validator. Artifact lanes:
`scripts/build-runtime-wasm.sh [--check]` (reproduces/validates the
committed `crates/rut-runtime/artifacts/rut_runtime.wasm`);
`scripts/build-fixture-providers.sh [--check]` (direct cargo builds for
fixture provider artifacts using the `scripts/wasm-flags.env` flags — it
never calls `rut`). Committed external provider artifacts under package
`host/<channel>/` are built by plain cargo with the documented recipes
(wasi `wasm32-wasip3` with `RUT_PROVIDER_WASIP3_RUSTFLAGS`, web-wasm
`wasm32-unknown-unknown` with `RUT_PROVIDER_RUSTFLAGS`) against a committed
`Cargo.lock`; the `rut` CLI never builds or checks them. Validation is authoritative at parse/pack/boot: manifest
`host.providers` rows, pack channel/regular-file gates, `rut-wasmcheck`
(`wasi` components against the manifest's declared imports, `web-wasm`
core modules), and the boot row join. Root `provider.lock.json` is the
committed artifact ledger (package/spec_hash/kind/target/artifact_path/
sha256/recipe; no `native` or `rust` entries), maintained by the documented
cargo recipe.

## Test-home law: tests live in `tests/`, never `src/`

Test code lives in `crates/rut-*/tests/*.rs` — each top-level file is its
own cargo integration crate. Multi-file suites are `tests/<suite>.rs` +
`tests/<suite>/<child>.rs`; shared fixtures live in `tests/common/`. No
test-only production material, in any rut-* crate: `src/` carries no
`#[test]`, no `#[cfg(test)]`, no `test-internal`, and no
`pub mod testing` (comments stripped), and no path under `src/` is a
`tests/` directory, a `tests.rs` file, or a `testing.rs` file. Tests are
ordinary external consumers of the crate's public API: production has no
test-only code, feature, or self dev-dependency (the gate also walks
every `crates/rut-*/Cargo.toml`, strips TOML comments, and fails on
`test-internal` or a self dev-dependency). The gate
(`crates/rut-testkit/tests/test_home_gate.rs`) walks every crate's
`src/` and manifests and fails loudly naming file + token on drift. A
suite asserts through the crate's existing public doors; a `pub(crate)`
field never flips to `pub` on a root-reachable type to keep a test
alive — if the pin requires private layout/state, re-express it at an
existing public door or delete the test.

## No backward compatibility: old inputs are absent or errors

The repository promises compatibility with no earlier version, name,
layout, format, API, wire field or behaviour. A compatibility lane is
not kept, not deprecated and not migrated: an old input or spelling is
absent or an error; an old name has no alias, no wrapper and no
fallback. Do not add a compatibility path for a downstream consumer, a
saved file, an old lock, an older client or an older toolchain. Every
shim, legacy cleanup path, legacy fallback, compatibility output field
and old-name wrapper is deleted — an old `format_version` or layout is
refused, never migrated, rewritten or cleaned (no migration branch, no
legacy directory probe, no compatibility rewrite). The source gate
`crates/rut-compiler/tests/no_compat_gate.rs` walks `crates/*/src`,
`pkgs/*/rut/src`, `pkgs/*/host/src` and `integrations/**/src` and
refuses the compatibility vocabulary and shapes; host-row fixture
identifiers (`legacy_ping`) are not compatibility behaviour and stay.

**No test-only methods:** production code never gains a method, accessor,
constructor, setter, or other door solely so tests can call it (no
`#[cfg(test)]` helpers, no test-gated `pub`/`pub(crate)` APIs, no
"for tests" hooks). A method that exists only to serve tests does not
belong in `src/` at all — do not hide it behind `pub(crate)`/`pub(super)`
either; remove it entirely. If a test needs something, exercise it the
way a real consumer would — through the crate's existing public surface,
as an integration test (`crates/<crate>/tests/`) asserting observable
behavior — or delete the test. Production internals that genuinely need
the behavior must keep it as production logic (inline it or derive it
from an existing production door), never keep a test-facing method in
`src/` by lowering its visibility.

## Landing law: agents never touch this checkout — plan, then `batch-plan-impl`

Agents never touch files in this folder. The main checkout stays on
`main` and is read-only for every session: no edit, write, delete,
stage, stash, commit, checkout, reset, or branch switch here — reading
(grep, `git log`, `cargo` into the ignored `target/`) is all a session
does in it. Every change lands one way, whatever its size:

1. **Plan.** Any "plan X" / "design X" / design-convergence work — any
   document meant to drive implementation later — starts by reading
   `.opencode/skills/plan-rule/SKILL.md` and following it. The core, in
   one breath: a plan is a LAW plus its derived changes, never a patch
   list — diagnose the old law that produces the observed behavior,
   replace it with one named mechanism, derive every edit from it; carry
   ground truth verified THIS session (`file:line`, grep-proven call
   sites); supersede outright with NO backward compat (shims, dual paths,
   kept-for-safety code forbidden; pinned tests update in the same
   change); package as self-contained phases that each leave every gate
   green, with disjoint-scope parallel tasks INSIDE a phase (never
   parallel phases); and pass the skill's pre-flight audit before saving.
   Plans live in `~/.opencode/plan/<slug>.md` (the slug names the law).
   A small mechanical change is a one-wave, one-task plan — never an
   excuse to edit in place. A saved plan is a proposal — it runs when the
   user says so ("go", "execute the plan", `use batch-plan-impl`), never
   because it was saved.
2. **Land.** On that ask, `batch-plan-impl` runs the plan unattended
   (`.opencode/skills/batch-plan-impl/SKILL.md`): the orchestrating
   session stays here on `main` and touches nothing — it pushes one
   batch branch, and every worker session does its task in one of the
   pooled `git worktrees` under `.worktrees/w<k>` (a persistent pool,
   gitignored: each keeps its warm `target/` across batches; locked
   while a session owns it — `git worktree list` names the owner),
   landing on the shared branch by
   replay + fast-forward push (`wt-sync push`) — never a hand-typed
   push, never a force. When the last wave's review closes, one landing
   session squash-merges the branch into `main` as a single commit and
   pushes it; the orchestrator fast-forwards this checkout (`ff main`)
   and deletes the batch branch; the slots are released (unlocked),
   never removed.

No session implements a plan by editing this checkout. A session that
finds itself doing so has broken this law: stop, leave the tree for
review, and hand the work to a plan.

## Scratch: where temporary experiments live

A session's notes — run logs, payload files, probe output — are small
and ephemeral: they live under `/tmp/opencode/<name>` (tmpfs: RAM-backed,
gone on reboot). A throwaway experiment that COMPILES is large and must
outlast a reboot's worth of work: it lives on disk under
`~/Documents/project/.exp/<purpose>/` (a sibling of the repo, outside
every git repository) — the experiment's worktree and its
`CARGO_TARGET_DIR` both inside that one directory, created when the
experiment starts and removed when it ends. Never a target dir under
`/tmp`, `/dev/shm` or `/run`: gigabytes of RAM, swapped away and lost on
reboot. These are three distinct homes: a test's scratch is
`rut_testkit::Scratch` (it dies with the test); a batch slot's `target/`
under `.worktrees/` is kept on purpose; a session's experiment lives
here.

## Frontend layering: one parse entry, lsp-wasm talks only to rut-lsp

**Call the layer whose abstraction you consume.** Document meaning
(classify, symbols, position math) → rut-lsp's
`doc` module. Syntax only (reprint, transform) → the grammar's one
entry `rut_ast::Doc::parse` (fmt does exactly this). Nobody outside
`rut-ast` drives lex/parse by hand; the one lex entry is
`Lexer::new(src).run(names, &mut budget)` over the raw `&str` — it names
every word into the unit's `Interner` and the token carries the id —
there is no
normalize/canonical pre-pass, and spans index the raw source (one
leading BOM skipped as trivia; `\n`, `\r\n`, and lone `\r` are each
one logical line break). The pipeline lives in the `Doc`.

- **One crate, three layers**: `rut-ast` is the lexer, the tree, AND
  its grammar — `src/lexer/` is the text/token base (source, tokens,
  spans, diagnostics — the lexer names every word into the unit's
  table), `src/ast/` is the vocabulary (the
  store, node structs, handles, the `AstPrinter`, the `Doc`),
  `src/parser/` is the grammar (the frame machine, the one entry
  `Parser::new(..).parse()`, the name gate and the primitive type
  names). They co-change on
  every syntax edit, so they live
  together; the layers stay nameable so the layer law below can forbid
  reaching into the grammar from read-only lanes. The `ast` module is
  a sealed `mod` (the same privacy wall as rut-lsp's `doc`), so the
  tree vocabulary is reachable ONLY through the flat crate-root
  re-exports.
- **The AST artifact law (v6)**: `Ast` stores PURE STRUCTURE — the
  typed nodes and their spans/verdicts, and nothing derived. NO src,
  no text, no tokens, NO interner (the parse entry's table rides by
  `&mut` — the package's, at the load — the store keeps structure only;
  a tree name is `Name { ident, span }` and its text is
  `Doc::text(name.span)`), and NO index: the tree geometry is a
  consumer's record (`TreeIndex::build`), never a field of the store.
  **The edge law**: a node's structural children are declared once,
  beside the node, as its `NodeChildren` impl (expression nodes in
  `expr_children`, home of the expression slot); every walker's
  recursion rides the public `children` doors; `arenas!` refuses a
  kind without one.
  The artifact is the `Doc { src, toks, ast }` — ONE file: `src` is the
  file's own single-file `Source` (the lexer knows one file; the doc is
  one file) holding the untouched raw text, every span indexes that raw
  source (including `\r`; one leading BOM is skipped trivia), and
  `Doc::text(span)` is the join (text queries are span×src joins over
  the doc's own raw text; nothing else stores text); a word token is
  `Tok::Ident(IdentId)` — its id in that same table. The lexer owns the
  cursor `{pos, len}`, the raw line table, and the one comment table
  (`Comment { span, next_code, nl_after, attachable }`); its only motion
  verbs are `skip()` and `skip_inline(n)`. The leaf layer is derived
  once at parse by `Lexer::new(&src).run(names, &mut budget)` in `Doc::parse`
  (tokens, comments with attachment metadata, raw line starts) — **the
  one budget law**: ONE `DiagBudget` per document, threaded lex →
  parser → `Ast::errors()`; the lex pushes its rows into it, the
  parser takes it BY VALUE and `finish` seals the panel (at most 32
  rows, the first `nesting too deep` row kept past the cap, one
  summary row when anything was dropped); a `Doc` is immutable after
  `Doc::parse` (the cold-only document law
  below). A PACKAGE is the package model's
  (`rut-driver/src/package/module.rs`): `ParsedModule { module_path,
  doc }` rows parsed once with `Doc::parse` into the package's own
  `Interner`. The compiler's `PkgFiles<'a>` borrows those `&'a Doc`s —
  row `i` addressed as `ModuleId(i)`, row 0 the root module file
  (`index.rut`, module path `index.rut`, name `""`); cold — read doors
  only, no parse, no owned doc, no mutation (a change parses a fresh
  `Doc`).
- **The filed-node law**: `rut-ast` knows one file — a `Span` is a bare
  range in one file's text and no type under `rut-ast` names a second
  file; the lexer, the grammar and `Doc` never lay files out — no base,
  no seam, no lift. The compiler walks one file at a time — the walk's
  own module (`Flow::in_module` carries it; no type holds an ambient
  current file); a handle, range or row kept past that walk is
  `InFile<T>` — the value UNDER its `ModuleId` (a position is
  `ModuleFileSpan = InFile<Span>` in `filed.rs`), read through ITS
  module's tree (`InFile::get(files)` / `.span(files)`); a declaration
  kept past its PACKAGE is `PkgFiled<T>` (`filed.rs` — the value under
  its `Spec` as well); a bare handle
  is a local of the walk in progress, filed under its module at its mint
  (`InFile::new(m, ..)`, `PkgScope::at` / `PkgScope::name_at`). The
  compiler's op table is `(pc, module_file, lo)`; a diagnostic is BORN
  with its module file key (`PkgFiles::diag`; the map keys the parse
  rows) and `label_diags` only spells it; lines are a module file's own
  (`PkgFiles::line_of` / `line_start_of`) — a stack frame in a child
  file reports that file's line. `ModuleFileSpan::NONE` is the one
  "no position".
- **The capsule law (v4)**: nodes are POD; parse constructs a document
  once and nothing mutates it afterwards — no field pokes anywhere.
  `Ast`'s construction doors (`new`/`alloc`/`set_root`/`set_errors`)
  are `pub(crate)` — construction is INSIDE the crate, so the
  compiler enforces the capsule: outside crates can only read
  (`root`/`errors`/`is_clean`/`span_of`/`is_incomplete`), even
  holding an owned `Ast` — and the store holds no derived index. The
  arenas are APPEND-ONLY slot maps: no slot is ever removed, no live
  tree contains a hole, and a handle always reads its one fixed node.
  Handles are minted by the tree, and every read is total — a read
  through a dead address is the loud index panic, never a silent
  `None`. Behavior
  lives on nodes and handles with the store as ctx (`h.get(ast)`,
  `root().items(ast)`, `slot.span(ast)`) — no smart objects, no
  per-node back-pointers, no builder ceremony. The same law governs
  the computed artifacts — `Doc` and `Document` (immutable after parse;
  read doors only, consumers hold the doc and borrow) carry private
  fields. The
  interner is one-way: its only doors are the forward
  `intern`/`lookup`; nothing reads a name's spelling back out of an id. Plain
  records (node structs, index rows, driver/lir rows, rut-lsp's
  wire-bound `Analysis`) stay open — many construction sites, no
  invariant.
- **One grammar engine**: the one engine entry is the constructor and
  the verb — `Parser::new(src, toks, lines, comments, names, diags)
  .parse()` — whole token stream in, finished `Ast` out; there is no
  free entry function. `Doc::parse` owns the call,
  and a package's load rides the same engine once per module file over
  that file's own tokens — no second parser to drift. One run is one
  file's tokens over that file's OWN line table; the engine is told
  NOTHING about files. The file is the parse unit (recovery, the BOM
  skip, and the once-per-parse nesting verdicts end at the file
  boundary), and no run reads across a file boundary.
- **The cold-only document law**: a `Doc` is immutable after
  `Doc::parse`; there is no mutation path. Anything that changes text
  parses the new text into a fresh `Doc` — the LSP's `Document::sync`
  is a cold reparse (its `version` keeps increasing). One parse path,
  one immutable artifact: there is no incremental lane to keep in sync
  with the cold parse.
- **Doors are questions**: no raw `src()`/`toks()`/`line_starts()`
  handouts on `Doc` — text is `text(span)`, lines are
  `line_of`/`line_span`, tokens are `tokens_in(span)`, `name_at(pos)`
  the fence residue. The tree geometry lives on the consumer-built
  `TreeIndex` (`node_at`/`parent`/`ancestors` over `AnyHandle`);
  `Ast` itself answers only `root()`/`errors()`/`is_clean()`/
  `span_of`/`is_incomplete`. Position questions walk the
  generic machinery (`node_at` → `ancestors` → `downcast`) — there is
  no `context_at` and no position-verdict enum: a feature is asked of
  a `(World, FileId)` pair — context, never a verdict. The editor's
  one classification of a caret is rut-lsp
  `resolve::Cursor` — a consumer of that geometry, not a second one.
- **Scoped token lane**: `name_at` is the fence residue, `tokens_in`
  the classifier's window — no other token interpretation crosses
  rut-ast. Outside the classifier (rut-lsp's `doc/tokens.rs` +
  `legend.rs`) and the locals pass's one brace scan (`world/locals.rs`'s
  `open_brace_at_end` — the source-end-hole probe reading
  `Tok::LBrace`/`Tok::RBrace` over the document's own `tokens_in`
  window to ask whether a scope span ends unclosed), no lsp code
  matches `Tok::`.
- **The span law (v3.1)**: a decl's span starts at its FIRST source
  token — modifiers included — and ends at its own terminator (`}` /
  `;`); a block's and a when-arm's span end at their own last token,
  and a block that never received its `{` spans nothing. The
  brace-bodied type decls (struct/interface/enum and
  the `primitive` family) also record `body_span` (the `{..}`
  region, braces included) — the head slice's right cut.
- **The modifier-node law**: modifiers are spanned records
  (`ModifierNode`/`ModKind`) carried by value on the decl in source
  order — a modifier is not an arena node, so `node_at` on one answers
  its decl; the old
  flag fields are gone — flags are DERIVED accessors on the node
  structs (`vis()`/`is_async()`/`is_static()`/`linkage()`/`ambient()`),
  single truth in the tree. Views derive `ambient`/vis the same way —
  nothing stored, nothing stale. There is no bracket-marker syntax:
  only the visibility/`async`/`static`/`const`/`offer`/`host`/
  `intrinsic` keywords ride a declaration or member, and any bracketed
  member word is an ordinary parse error.
- **The one-record law**: `struct` is the only user-defined record
  declaration — `class` is an ordinary identifier, not a keyword, not
  a declaration, not a node. Field visibility is the seal on the
  literal: `C { .. }` is legal at a site iff every field of `C` is
  visible there (the one home is `Compile::field_vis_err`), and the
  every-field-covered law still applies once it is legal.
  No struct has a call form: construction is a struct method
  (`C::new(..)`) or a record literal where every field is visible, and
  no bracket marker designates a member. **The no-disposal law**: a
  value has no user-defined death hook — at refcount zero the runtime
  nulls weak watchers and tears the cell down inline through the
  iterative worklist, with no user code and no guest drain.
- **The node law** — a module is a FILE keyed by its **module path** —
  the file's path under `src/` (`index.rut`, `a/b.rut`,
  `a/b/index.rut`) — one row of its package's `ModuleTree` (the
  one-module law). The stem of that path is the module's NAME
  (`ModuleEdges::name_of`: `index.rut` → `""`, `a/b.rut` and
  `a/b/index.rut` → `"a/b"`), derived when source spells one and never
  a row's identity. `ModuleTreeBuilder::add_row` keys the row by its
  module path and records the doubled spelling (`ModuleTree::doubled()`:
  `x.rut` beside `x/index.rut`); the graph gate reports each doubled
  spelling as I4, naming both module paths (the load is infallible and
  never panics on package input). The only stem door is
  `ModuleTree::row_of_stem`, which calls `ModuleEdges::probes` (never
  re-spells the probe order). Ancestry is pointer-following, and the
  module path is the module's whole identity — nothing declares a module
  in source.
- **The LSP verbatim law**: decl text in hover/completion is a
  `Doc::text(span)` slice on the OWNING document; only source-less
  text (inferred or absent — e.g. inlay hints) is rendered.
  fmt reprints literals as span×src slices too (radix / underscores /
  escapes / hash levels survive) — the fmt lane re-derives nothing
  but parens and layout.
- **The parse entry law**: there is ONE entry, `Doc::parse(src,
  names) -> Doc` — always a tree, no mode, no recovery knob. It takes
  the source BY VALUE (it moves into the artifact) and the name table
  BY `&mut` — the package's, at the load (the parse interns into it;
  the store keeps no interner). There is no opts row: the lexer's
  one `Comment` table rides every parse and parser chains consume its
  attachment metadata directly; there is no `graft_table` and the
  grammar never consults comments. A lane pairs the cold parse with
  `ast.is_clean()` / `ast.errors()`. The internal engine under the
  entry is one constructor and one verb — `Parser::new(src, toks,
  lines, comments, names, diags).parse()` — whole token stream in,
  finished `Ast` out; there is no free entry function. `Parser::new`
  audits the token stream once and `Parser::parse` audits the whole
  tree once (spans ordered and inside the source, child inside
  parent, every `ErrorNode` carrying a row — or, once the panel's
  32-row cap has overflowed, marking where rows were dropped) — law
  6's two whole-data audits. **The one head
  law**: one item-head derivation table in the parser answers every
  head/boundary consumer (`at_decl_head` the sync boundary,
  `decl_head_kind` the statement-position refusal; `function (` is
  the closure head, never an item head) — no second keyword table
  (`sym::RESERVED_KW` is the one).
  **The let-rung law**: a `let`/`const` whose name parsed keeps its
  node — a real `LetStmtNode` with the damage in its `Error` slot; no
  typed/untyped distinction. The recovery
  ladder: part damage → `Error` slots beside the survivors (every slot
  enum carries `Error(Handle<ErrorNode>)`); identity damage → fences
  (an `ErrorNode` covering the unparseable region, landed by the
  frame that keeps it, in the list it belongs to; after the budget
  overflows a list whose last slot is already an `Error` drops the
  fences that follow — the fence bound); lex rows → root-level
  pre-seeded fences (the doc's
  managed prefix, built by the cold parse). `ast.errors()`
  is the flat ordered view of every diag (the panel); the
  positional view is the `ErrorNode`s in the streams.
- **`rut-lsp`'s `doc` module is the only grammar lane**, and its
  parse lane is `Document::parse` (one mode — the one cold parse).
  The module is
  SEALED (`mod doc;` — a private decl hides even its own `pub`
  items), so the queries spell `crate::doc::…` and no consumer
  reaches past the ABI; `rut-ast` stays as shared tree vocabulary,
  `rut-driver` is another lane and `rut-ast` also owns the name table
  (`sym`/`Interner`/`IdentId`). The grammar tests drive the
  parser via rut-ast's own test suite (the sanctioned seam, like
  the futures LocalPool). The LSP side pins the
  same grammar through its public door (`tests/corpus.rs` analyzes the
  corpus fixtures envelope-style). (The wasm face
  `rut-lsp-wasm` layers one crate higher: its only language dep is
  `rut-lsp`.) And since the privacy wall the WHOLE crate is sealed
  the way `doc` is: **rut-lsp's public surface is `Lsp` +
  `env::Io`** (`WakeFn` rides beside it — the face implements `Io`
  for `JsEnv` across the crate boundary, and the test mocks
  implement it too); `doc` and every struct are private impl —
  the JSON envelopes are `String`s, so `wire` carries no public type
  either. The face's deps (rut-lsp + the wasm trio) are the layer
  proof: it spells `rut_lsp::{Lsp, env::…}` and nothing else.
- **The one-way interner law**: `Interner` is a lookup and nothing
  else — text in (`intern`), id out (`intern`/`lookup`). No code, in any
  crate, through any door, reads a name's spelling back from an id. An
  id is for comparing; text enters through exactly two doors — a source
  name's own span (`Doc::text(name.span)`) or a synthesized row's label,
  rendered once at mint from its structure. The well-known range
  `0..WELL_KNOWN.len()` is answered FIRST by a compile-time index over
  the rows (`sym::index`, a fixed byte trie — no heap, no per-instance
  rows), so `Interner::new()` allocates nothing and a well-known word is
  never hashed. The lexer names every word: `Tok::Ident(IdentId)` is the
  token's id in the unit's table, a grammar word is a `WELL_KNOWN` row
  (`sym::RESERVED_KW` is the keyword table, ids), and the parser compares
  ids — no parser site reads a word's text; the parse interns one
  synthesized spelling only (the tuple-field index). A consumer that must
  spell a keyword with no span to slice owns its labels (the LSP's
  keyword completion tier), pinned by test against `sym::RESERVED_KW`.
  A table is one unit's — the
  formatter run's, the LSP world's, a compiler package's — and
  `Name::in_names` is the one door between two tables (the
  package-name-table law). `Interner`, `IdentId` and the well-known
  `sym` table live in `rut-ast` (`rut_ast::sym`), and `Name` is the
  compiler-owned row label in `rut-compiler`'s private vocabulary.
  The source gate `crates/rut-compiler/tests/one_way_gate.rs` watches
  `rut-ast` in place of the retired vocabulary crate and refuses
  the reverse doors (`interner.name(`, `.names()`, `sym::text(`) and the
  spelled-structure shapes (`.split_once('<')`, `.starts_with('#')`, …).
- **The one-world law**: every file in the session's world — the
  open doc, builtin's tree, the walked deps, the
  workspace pushes — is
  one `File { doc, stamp, open, index, decls, locals }` in one `World`
  (rut-lsp's `world/` — the store in its `mod.rs`, the per-node views
  in `views/`), keyed by origin; opening adopts the stamp its loader
  laid down, an open file's buffer is the truth for every reader, and
  `Lane::Scratch` files are visible only as themselves. The doors
  answer through typed views over `(doc, AnyHandle)` — a view's
  verbatim text is a span×src join on the owning file's document, its
  line is `doc.line_of`, its `ambient`/vis derives from the modifier
  chain. Chain preferences have ONE home each: `type_decl` the
  mounted-over-embed rule, `functions` the 0/1/many honesty rule
  (a `Vec`, not a row), `member`/`members` the member law,
  `use_exports` the mod-walk gates, `bare` the
  locals+ambient+auto-import merge — and `prefer_mounted` the
  mounted-over-embed pick (a real store mount outranks the embedded
  prelude). The feature doors (`definition`,
  `references` in `feature/`) consume the world; the plan's
  `get_declaration` is consciously ABSENT — the wire spells no
  declaration request, and `prefer_mounted`'s single decision point
  makes the inverted walk a local change when one arrives. The world
  mutates in place per mount/sync/close — rebuilt never.
- **No mirrors**: the language laws rut-lsp lives by have ONE home,
  in the compiler's crates — `ModuleTree::vis_crosses`,
  `ModuleTree::reexport_edge`, `ModuleTree::namespace_child` (visibility,
  the re-export and namespace laws, the
  display-path law: a diagnostic names a module's file by its
  root-relative module path) and `ModuleEdges::resolve` (the resolver). An LSP
  copy of any of them is forbidden: the adapters in `resolve::mods`
  carry the world's stamped files INTO the pure walks; they never
  re-spell a law beside it.
- **The compiler class face**: `rut-compiler`'s modules are all
  private; its one public face at crate root is the capability classes
  (`Compiler`, `Compilation`, `ModuleTree`, `ModuleTreeBuilder`,
  `ModuleEdges`) plus the data and result records they speak
  (`PackageDiag`, `Emitted`, `OfferSig`, `HostDemandRow`, `EmitError`,
  `Spec`, `ModuleId`, `SpecRefused`, `refusal_msg`, `PackageInput`).
  Host-row identity (`HostKey`, `HostBindings`, `HostRow`,
  `HostBindingId`) is compiler-internal; the emitted `HostDemandRow`
  records are the public data face. `Compilation` carries structured `PackageDiag`
  rows and `emit_wasm`; no package view, rendering, AST JSON, dump or
  host-row query lives there — the driver `CompiledRun` owns
  presentation. Inside private modules
  every item is `pub(crate)`/private unless it is on that root face —
  least visibility, and no test-only public doors; the source gate
  `crates/rut-compiler/tests/public_face.rs` pins the exact root
  `pub use` set, the absence of `pub mod`, and the no-bare-`pub` rule
  in internal implementation files.
- **The tree-is-the-index law** (Law 1): the parse leaves each module's
  root items as a list (`ModuleNode.items`; `PkgFiles::items(m)` hands it
  back as a slice). Nothing copies that list and nothing is built from it
  up front: no `Decls`, no per-kind vectors, no name→decl table on
  `Pkg`. A lane reads declarations where it has the reason to —
  `files.items(m)`, kind by `match`, every fact off the node (`vis()`,
  `is_async()`, `linkage()`, `generics`, `path`, `names`); a handle is
  filed from the local as `InFile { file: m, value: h }`. A question
  several lanes ask is a door on what owns the answer —
  `PkgFiles::items(m)`, `Pkg::decl_named(m, id)`,
  `Pkg::modules_declaring(id)`. An import edge (`import … from` /
  `export … from`) is a root item: the only place the grammar has for
  one is a module file's root item list, so the list is also the
  complete index of a file's imports and re-export edges; `collect` and
  the import index reads `files.items(m)` and nothing nested; every import
  edge of a file is known before any of its bodies compiles, so level 1
  is finished when the first body starts — why `FnCompiler` holds
  `&PkgScope`. A name the compiler compares is an id; text is sliced only
  to render, or to cross into a text-keyed structure (the shared
  `ModuleTree`, the loader's rows).
- **The scope-types-build law** (Law 2): a package compiles alone (K1).
  Its compile owns its import resolution (`ImportResolver::resolve`) and
  its inputs (`CompileInputs`); it receives a read-only `PackageTable`
  and the graph's `CompiledDeps` — never another package's source or
  tables. Its compile owns the name world (`PkgScope` — the package's
  names, levels 1–4 of one scope chain, asked from a module, complete
  after `declare`), its local type table (`Types` — identity, layout,
  placements and instantiations, keyed by `TypeKey` through `Keys`), the
  typed IR and templates, and the compile's diagnostics and emitted
  bodies (`Build`, which owns its own code sink `ProgramCode`); it
  answers one `PkgCompiledData` through `Compile::snapshot`. No package
  compile mints a program id. `Compile` is the open actor every stage is
  a method on — it owns the name world, the type table, the host rows,
  the emit handle and the compile's name table (beside its inputs, the
  walk position and the bound/surface answers); a stage is a method, and
  its working state dies with it; a stage boundary passes a named record
  (`CompileInputs`, `HostRows`, `Bound`, `GraphOutput`,
  `PkgCompiledData`). The file is a parameter of a question: a resolver
  door takes the module it resolves in; the only current file is a walk's
  own (`Flow`'s), and it never outlives the walk. The actor's position
  (`owner`, `owner_module`, `body`) lives on `Compile` alone; the one
  save/restore door is `Compile::in_owner`. Every compile
  has its own tables (`PkgScope`, `Types`, `Build`); nothing is shared
  across packages. A name resolves where it is written: the body's
  `FnScope` chain of frames (a lambda or async block pushes a child
  frame over its parent), and a miss at the root is the caller's
  fallthrough to `PkgScope::lookup(in, id)` (levels 1–4, precedence the
  order of the levels); the private wasm backend reads the retained
  typed IR over the linked program's tables (nested lambda/async child
  bodies ride their parent). `FnCompiler` holds
  the actor and reads the package scope as `self.compile.scope`; a body
  never binds in the package scope (an import edge is a root item, so
  level 1 is complete before the first body). A scope maps
  names to declarations; the types map structure to identity;
  a field keyed by a name lives in `PkgScope` (`alias_targets`,
  `foreign_inherents`), one keyed by a type or structure lives in
  `Types`. On `Types` a door is named for its job (read
  `table()`/`type_name`/`iface`; find `find_inst`/`find_iface`; place;
  resolve; record/ask; predicate `is_err`/`mentions`) — the receiver
  already says *type*, so a door there does not: no `mk_*`, no `add_*`,
  no `ty_is_*`, no `ensure_*`. `Compile::place`/`place_iface` place keys
  into a local table; `Compile::ty_name` and the Linker's `GraphLabels`
  are the compile-side and link-side label doors (one label law in
  `keyed/label.rs`); `Types::name` does not exist. `Build` owns the
  compile's declarations (`put_decls`/`decls`), templates
  (`put_templates`/`templates`), specializations, body entries, consts,
  `DispatchRows` and diagnostics; `Compile::typecheck_own` records typed
  IR and `Compile::typecheck_templates` records the template closure. The
  one-word clause is **the one-spelling law** below.
- **The one-module law** (Law 3): in the compiler a module is one row:
  `ModuleId(i)` is node `i` of `Pkg.modules` and row `i` of `Pkg.files`,
  whose items are `files.items(ModuleId(i))`; `ModuleFileId` and the doc
  bridge do not exist; `InFile<T>` files its value under a `ModuleId`.
  The package's module tree is `ModuleTree`, spelled `Pkg.modules`; its
  files are `PkgFiles<'a>`, spelled `Pkg.files` and borrowing the package
  model's `&'a Doc`s. The compiler's `Pkg::load` is the transient
  projection of one `P: PackageInput` row: it sorts the package model's
  parsed module rows by `name_of(module_path)` (asserting the first row
  is `index.rut`), builds the borrowed map and lays the `ModuleTree`.
  The package model owns the parsed modules — one `Doc` per file in
  `ParsedModule { module_path, doc }` plus one package `Interner` — and
  the compiler holds only borrowed docs/names plus transient dep/dev-dep/
  capability snapshots and the owned `ModuleTree`/`Spec`. Provenance
  `declared_by: Option<Spec>` rides the model and the table's row
  `LoadedPkg { pkg, declared_by }`; the dep door answers heads
  (`PackageTable::resolve_dep`). Loader helpers live in
  `rut-driver/src/package/module.rs` — `stage_children` (parses each
  module once into the package table), `own_edges`/`own_edge_sites`
  (parsed-doc edges), `resolve_graph` (the pure reachability walk the
  loader and the editor's dep walk ride), `SpecLookup`/`SpecEdge`/
  `MidMiss`; the compiler keeps only the pure language law
  `ModuleEdges::{name_of, resolve, probe_rows}` and
  `SpecRefused`/`refusal_msg`. The editor lays its own trees from the
  world's stamps (`ModuleTreeBuilder::add_row`/`set_reexports`;
  `PkgTree::file_of`). `ModuleTreeBuilder::add_row` records a doubled
  spelling beside the specifier's refusal (the specifier refuses
  both-present at the edge; parsed input carrying both is recorded as
  `doubled()` and reported by the graph gate's I4 diagnostic naming both
  module paths).
- **The file-is-the-module law**: a module IS a file — a package's
  module set is exactly what its own-package import edges reach from
  `src/index.rut`, staged by the package model's `stage_children`;
  nothing in source declares a module (there is no `mod` item), and a
  file no edge reaches is not in the package. An import cycle between
  files is refused (G7); a re-export cycle stays G5.
- **The specifier law**: `spec_kind` in rut-ast is the one spelling
  check — `@`/`@/a` names from `src/` (own-package), `./`/`../` from
  the importing file's directory (own-package), a bare name a
  dependency's barrel (`PackageTable::resolve_dep` answers it). An own
  stem probes `{stem}.rut` then `{stem}/index.rut`
  (`ModuleEdges::probes`); both present is the loud ambiguity, and a
  package carrying both records the doubled spelling in
  `ModuleTreeBuilder::add_row`.
- **The namespace law**: `import * as x` binds `x` to the target
  module's export surface, reached only as `x::name`; a surface nests
  only through `export * as y` re-exports — never a member spelled
  into the namespace.
- **The three-tier visibility law**: items spell `export` /
  `export(pkg)` / unannotated file-private; members spell `public` /
  `public(pkg)` / unannotated file-private. `Vis::Super` and
  `pub(super)` are gone — three tiers, one dial per tier.
- **The member dial**: struct members keep a separate visibility dial
  spelled `public` (`public`/`public(pkg)`/unannotated); `export` never
  rides a member, `public` never rides an item — the item tier's word
  is `export` alone.
- **The keyed-package law**: keys name program-wide (`NodeKey { pkg,
  module, node }`, `TypeKey`, `IfaceKey`, `BodyKey`, `ConstValue`,
  `GenericParamKey`, `MemberKey`, `IntrinsicId`, `CapabilityKey`); local ids
  reference a package's own tables (`LocalTy`, `LocalBody`, `LocalIface`,
  `LocalConst`, `LocalSlot`) and no two packages' local ids are compared
  (`Compile::place` is the compile's own placement; `place_iface` lays a
  descriptor by key; the `Compile` read doors answer a foreign owner
  from `deps ∪ closure`). A package compiles once into its **compiled
  data** `PkgCompiledData` (never "the record": `modules` with
  `ModuleRow.module_path`, `surfaces`, `decls`, `types`, `ifaces`,
  `bodies`, `consts`, `templates`, `specializations`, `offers`,
  `dispatch`, `host_rows`), and `keyed/` and `link/` are source-free.
  Compiled host rows are `HostRowRecord { key, decl, host_key, params,
  ret, type_params }` rows (the `host_rows` list). The stage table is
  `Compile::schedule`'s one schedule:
  `Compile::lay_hosts` → `Compile::bind_deps`/`Compile::check_bound` →
  `Compile::declare_all` → `Compile::typecheck_own` →
  `Compile::typecheck_templates` → `Compile::lower_bodies(Published)` →
  `Compile::build_vtables` → `build.record_offers` →
  `Compile::mint_rows` →
  `Compile::lower_bodies(Private)` → `Compile::enumerate_closed_unions` →
  `Compile::build_vtables` → `Compile::snapshot`; the two bands keep each
  package's body order, and there is no instantiation queue (`mono` holds
  the dispatch-table fills only; a specialization is lowered where it is
  asked through `Compile::specialize`). The Linker numbers every closed key and
  renumbers every reference; template `params` are `GenericParamKey`
  rows; a `CaptureCell`/`Derived` row is the only stored label; host
  rows key by their declaration (`BodyKey::Node`) and carry the
  structured `HostKey` in `HostRowRecord`; the Linker maps it through
  `HostBindings` to a dense `HostBindingId` and records one compiled
  `HostDemandRow` (with the exact package `Spec`, `module_path`, leaf,
  `row_hash`, shapes, `is_async`) — the wasm backend emits the guest's
  uniform `h{:08x}` import (no `EngineNative`, no async-family key, no
  registration string). A module is its file keyed by its module path
  (`ModuleTree::row_of_stem`
  is the one stem door through `ModuleEdges::probes`; `add_row` records
  doubled spellings).
- **The package-name-table law**: an `IdentId` is a local id of ONE
  table. Each package owns its name table — the package model's
  `PackageData.names`, minted when the package's modules are parsed
  once (`Interner::new()` in `package/module.rs`) and handed to the
  compiler as a borrowed `&Interner` via `PackageInput::names`; nothing
  writes it after the load; `Compiler` is a stateless entry over
  `&[P]` (`P: PackageInput`), and `Pkg::load`/`PackageTable::load` mint
  no table (N1). A compile owns its table — `Compile::over` copies the
  package's (`pkg.names.clone()`, the one constructor site); the ACTOR
  owns the table and every stage borrows it as `&mut self.names`; it
  dies with the compile (N2). No two tables' ids
  are compared, in any crate; the only universal ids are the well-known
  prefix (`sym::*`, `IntrinsicTable`, the boot rows — N3). A name crosses
  a package boundary as a `Name` (its spelling beside the owner's local
  id): everything `PkgCompiledData` and the typed IR carry is a `Name`,
  the one bare `IdentId` under `keyed/`/`typed/` being `BuiltinOp.symbol`
  (N4). The crossing is one door: `Name::in_names(&mut Interner)`
  interns the spelling, and over data `PkgCompiledData::in_names` (on
  the key and typed-IR walkers) re-mints each reached owner once through
  `Reached::in_names` — called only from `Compile::over` before the
  first stage (N5). Import resolution runs in `Compile::compile` before
  the crossing: `ImportResolver::resolve` — the package's own stage,
  with no compile table — matches an import leaf against its own trees
  and its dependencies' compiled data by the leaf's source spelling, and
  the `ImportIndex` records keys and the consumer's own alias ids, never
  a dep's name id (N6). The Linker owns one link-local
  table and re-mints every laid `Name` into it; well-known ids keep
  their ids, so the program's other names are program-unique per
  spelling (N7). Discovery parses once into the package's own table:
  `package::module::stage_children` takes and fills the package
  `Interner`, never a scratch table (N8). The one-way law
  stands — no door reads a spelling back from an id, and `in_names` is a
  forward intern of the spelling the `Name` already carries (N9). The
  gate is `crates/rut-compiler/tests/local_names_gate.rs`.
- **The typed-IR and wasm-emission law**: the intermediate is **the
  typed IR** (`typed/`): typed (every node carries its `TypeKey`), keyed
  (`LocalRef { up, binding }`, `GenericParamKey` leaves), op-free, and
  open exactly where `T` matters; the typecheck half emits no executable
  op references (gated). There is NO executable op-stream lowerer:
  `pkg/lower/` collects and retains each body's typed IR (nested lambda/
  async child bodies, field-initializer specializations, referenced body
  keys) and `Compile::place`/`place_iface` remain the crossing/placement
  door; the Linker only numbers/renumbers. Code shaping happens in the
  private structured core-wasm backend (`wasm/`): `Compilation::emit_wasm`
  places `RuntimeIntrinsic` nodes (`FuelTick`/`CancelCheck`) on an
  emitted copy of the retained bodies (`typed/placement.rs`), lowers sync
  bodies to structured wasm statements and async bodies to state-record
  poll machines (`wasm/lower.rs`), builds the static image + tables
  (`wasm/ctx.rs`), and encodes the guest module + `Emitted` metadata
  (`wasm/emit.rs`). Crossing read doors stay `decl`/`template`/
  `decl_facts`/`body_key`; no body reads another's source or IR.
- **The generic law** (Law 4): the owner compiles once — a package is
  compiled exactly once, nothing is replayed or seeded into it, and its
  program is never replaced. A generic body is checked once, in its
  owner, by `Compile::typecheck_templates` against its `#<param>` placeholder
  rows; the check records the package's diagnostics in `Build.diags`,
  records a `Template { decl, name, params, ir }` in the compile's
  template closure, and emits nothing (no bodies, no rows, no stubs). A
  **specialization** is lowered where it is asked: `Compile::specialize`
  substitutes the template's `GenericParamKey` parameters with the
  concrete `type_args` over its typed IR, places the keys through
  `Compile::place`, lowers the body in the owner's compiled data and
  memoizes `Specialization { generic, type_args, body }` in `Build`. A
  same-key recursive call returns the reserved `LocalBody`; a
  different-args recursion on the active declaration is refused by name
  as an instantiation cycle, carrying the owner's `Spec` and span. One
  body ships per `BodyKey` program-wide: the Linker keeps the earliest
  copy and every consumer's reference renumbers to it. The compile's
  table (a copy of its package's) is a parameter of every door that
  interns (`&mut Interner`), never a field of `Types`. The vocabulary is
  `Template`, `specialization`, `Compile::typecheck_templates`,
  `Compile::specialize`; *seed*, *request* and
  *carried* stay dead.
- **The keyed Linker law** (Law 5): a package's tables speak local ids
  (`LocalTy`, `LocalBody`, `LocalIface`, `LocalConst`, `LocalSlot`) and
  keys (`NodeKey`, `TypeKey`, `IfaceKey`, `BodyKey`, `ConstValue`); no
  package compile mints a program id beyond the shared boot `Fixed` prefix
  (K14; `Keys` seeds both shapes, `Fixed(id)` and `Opt(Fixed(e))`, and
  there is no canonicalizer). The Linker is the only minter: it assigns
  program type, interface, const and body ids in a first pass (skipping
  open rows — `key.mentions_generic_param()`), lays rows and key-based
  descriptors in a second pass using both maps, maps local slot offsets
  into the program topological iface slot table, renumbers each kept
  body's types and retained typed-IR references, and answers the
  compiler-private `Linked` program (type/interface/dispatch tables +
  retained typed bodies + host-row entries; no executable IR artifact).
  One row per structure (`TypeKey` is the identity; `TypeTable::intern`
  over the one program table), one body per key (`BodyKey`; the earliest
  kept copy ships). The Linker's last acts are the missing-body/vtable/
  host-constraint/duplicate-`HostKey` checks and an
  unsettled-reference proof (an unresolved body is a source-spanned
  diagnostic naming the target package/declaration, never an internal
  tag); `Compilation::emit_wasm` then places
  runtime intrinsics, transforms async bodies, encodes one structured
  core-wasm module and answers `Emitted` + `HostDemandRow`s (with a
  program-wide binding-id collision check). A key names its
  declaration — `(Spec, ModuleId, node)` as `NodeKey { pkg, module,
  node }` — and carries no spelling after the name is resolved; every
  `BodyKey` is `BodyKey::Node { node, type_args }` (no `EngineNative` or
  family body key), while a host row's identity is its compiler
  `HostKey`, resolved by `HostBindings` to `HostBindingId` and one
  `HostDemandRow`. A parameter is its generic's
  `GenericParamKey` row, asked of its declaration, never a name scan; no
  checker door compares two rows' structure. `DoubledSpelling` is on the
  crate root's public face.
- **The unified host-row / provider law**: host functions are ONE row
  model across compiler, ABI and host, split by one compiler identity, one
  provider SDK/encoding (external artifacts) or `rut_host::rust` typed
  rows (in-process `kind:"rust"`), and one runtime binding id. Beside
  ordinary `Linkage::Plain`, the two host-related source linkages are
  `Linkage::Host` (`host function`/`host async function`) and
  `Linkage::Intrinsic` (compiler-lowered inline/launcher/codec rows and
  runtime-exported builtin rows); every builtin row lowers to a
  `rut:runtime` call or inline wasm and **never** becomes a host demand or
  provider row. A host row's compiler identity is `HostKey { spec: Spec,
  module: ModuleId, name: Box<str> }` (`HostKey::for_decl` forces
  `ModuleId(0)` only for the marked engine prelude `Pkg.engine_builtin`).
  The demand record is `HostDemandRow { package: Spec, package_name,
  module_path, leaf, row_hash, binding_id, type_params, params, ret
  (answer-only inner T), is_async }`; `RowHash` is
  `rut_abi::provider::row_hash(RowSpec { package_name, module_path, leaf,
  type_params, params, ret, is_async })` (spec-independent; module_path is
  the `src/`-relative file path; generic rows prepend `type_params`
  `Shape::elem(TY_UINT32)` leaves); `HostBindingId = u32(hash(Spec, RowHash))`
  with a program-wide collision check in `Compilation::emit_wasm`; the
  guest import field is `h{:08x}(args_ptr:i32,args_len:i32)->i32`. The
  `rut-compiler` public face carries `Emitted`/`OfferSig`/`HostDemandRow`/
  `EmitError`/`Spec` (host-row identity `HostKey`/`HostBindings` is
  compiler-internal); no `Func::Host`/`FuncCode` executable IR row exists. `rut-abi::provider` is the ONE hash/descriptor/
  packet/ABI home used by both compiler demand generation and the SDK.
- **The host-provider law (the three-kind provider law)**: a host-provider
  declaration is exactly one of three kinds: `wasi`, `web-wasm`, or `rust`.
  `wasi` is the portable default — a **WASI 0.3 component** (`kind: "wasi"`,
  exact target `wasm32-wasip3`, artifact under
  `host/wasi/wasm32-wasip3/…`, `abi: 1`, optional `imports` catalog v2
  WASI package groups); `web-wasm` is the browser core-module exception
  (`kind: "web-wasm"`, exact target `wasm32-unknown-unknown`); `rust` is a
  declaration-only in-process row joined by explicit embedder registration.
  There is no native provider kind: no manifest spelling, target triple
  law, channel, artifact, loader, allowlist, wake vtable, or native
  out-param ABI. Preview1 support is dead: no preview1
  target/channel, no `wasi:stdio`/`wasi:proc`/`wasi:fs` capability names,
  no `wasi_snapshot_preview1` symbol allowlists, no preview1
  loader/validator — old manifests, locks, and artifacts are refused (no
  compatibility lane). Implementations are either
  package-local external provider artifacts declared in the manifest's
  `host.providers` (`kind: wasi | web-wasm`, exact `target` —
  `wasm32-wasip3` or `wasm32-unknown-unknown` — `artifact` under the exact
  channel dir `host/<channel>/…`, `abi: 1`, optional `imports` catalog v2
  names; `wasi` rows declare WASI package groups only, `web-wasm` rows
  browser groups only; no `entry`/priority/glue; strict grammar on the one
  `rut_driver::Manifest` carrier (owned by the package model's `package::manifest`), or the in-process `kind: "rust"`
  declaration — exact closed shape `{ "kind": "rust", "abi": 1 }` with no
  `target`/`artifact`/`imports`/`entry`/`url`/`path` or other field,
  `abi: 1`, duplicate rust rows refused, and `rust` may coexist only with
  `web-wasm` rows (never `wasi` in the same manifest). A rust row
  is declaration-only: no artifact path/file/bytes, no `host/rust`
  channel (files there are refused), no pack/identity provider-file entry
  (manifest bytes still enter `Spec`/zip digest), no `provider.lock.json`
  entry, and nothing to build/check (external rows are rebuilt with plain
  cargo; a rust lock entry refuses loudly). External provider descriptors are spec-independent
  (`package_name` + rows `{row_hash, type_params, params, ret, is_async}`);
  exact `Spec` binding lives in the loader's demand records.
  **Two artifact shapes, one seam**: the core C ABI v1 (`rut_host_*`
  exports, result blocks, exported `memory`, wake import `rut:provider_api
  .wake`; `web-wasm` core modules only) and the component
  ABI (`rut:provider@1.0.0` interface `api` in `crates/rut-abi/wit/
  rut-provider.wit`: `outcome { status: u8, refs: list<u32>, payload:
  list<u8> }`, `describe() -> result<list<u8>, string>`, `call(row-hash,
  args) -> outcome`, `call-async(token, row-hash, args) -> outcome` async,
  `cancel(token) -> result<_, string>`, `opaque-drop(local) ->
  result<_, string>`; `list<u8>` envelopes, canonical ABI copies, no raw
  provider memory/pointers, no reset export — reset cancels/drops
  in-flight and recreates the Store/Instance). Both normalize into
  `ProviderOutcome { status, refs, payload }`: each core-ABI adapter
  decodes/frees its own result block and the component adapter returns
  canonical-ABI values directly. `ProviderDriver` in `rut-host` owns
  selection, descriptor/exact-`Spec` row matching (missing/extra rows
  always reported with package Spec/kind/target, demand locator,
  row_hash/type_params/is_async — never count-only; shape/async mismatch
  names locator and both hashes; explicit-Spec rust errors name declared
  Spec(s) vs injection refused only for undeclared names/Specs), opaque
  translation,
  host-future records (eager first poll, unique generation-tagged ids,
  cancel barriers), `WakeSource::{WebWake, BrowserFetch, Timer, Rust,
  WasiComponent}`, result tokens, the global `OpaqueTable`
  (dedupe/refcount/generation fence), capability hosts, and ordered
  reset. `ProviderPolicy` in `rut-host` owns grants: catalog v2 defaults
  grant `wasi:cli`/`wasi:clocks`/`wasi:random`/`wasi:http`; `wasi:
  filesystem` requires an explicit `preopen`/`grant_wasi_capability`;
  `wasi:sockets` requires explicit `grant_wasi_capability`; browser
  grants (`set_browser_grants`) apply catalog v2 browser capabilities
  (`browser:console`/`browser:fetch`) only to mounted web-wasm packages
  whose manifest declares them; `validate_entries` rejects
  grants/preopens for unknown packages/Specs; there is no native
  allowlist or `allow_native` door.
  A component's actual WIT imports must each be declared and granted to
  that exact `(package, Spec)`; unknown/undeclared/ungranted imports fail
  boot naming Spec/import; a grant for an unimported capability is
  harmless. Engines implement only instance adapters: `rut-wasmi` loads
  only web-wasm core modules (own Store/Memory); the native engine
  `rut-wasmtime` has the WASI 0.3 component adapter
  (`ComponentProviderInstance`: wasmtime component
  Store, `wasmtime-wasi` p3 + `wasmtime-wasi-http` p3 outgoing-handler
  only when `wasi:http` is granted, preopens from policy, captured
  stdio -> `OutputCapture`, compile/import/export validation via the
  component validator; sync `call` blocks only the caller; async
  `call-async` runs on a host-owned component worker thread with
  `token = fut_id`, completion wakes `WakeSource::WasiComponent`; cancel
  invokes WIT `cancel`, reset cancels/drops and recreates; a call/async
  trap or panic is a contained FAILED/Panic outcome (a cancel/opaque-drop
  or session trap is contained to that command), the poisoned Store is
  recreated before the next command or reset, and reset succeeds after a
  trapped row; failures map to existing trap/result rules; a core module
  under `kind: "wasi"` is rejected at boot) and joins explicit in-process
  `rust` registrations, never loading a native library. `rut-provider`'s
  `provider!` branches by target: `web-wasm` core C-ABI expansions
  (`wasm32-unknown-unknown`) and `wasm32-wasip3` generates
  `rut:provider/api` exports via `wit-bindgen`; `async_row!` takes an
  `async fn` handler returning `RowOutcome<T>` on the p3 lane while core
  lanes keep `AsyncPoll<T>` (including `Poll(continuation)`) and the
  `rut_provider::fetch::{FetchPoll, poll_fetch}` terminal helper. SDK rows
  share one type grammar (primitives, `string` → `RutStringHandle`, `bytes` →
  `RutBytesHandle`, `[T]` → `RutArrayHandle<T>`, `map<K, V>` →
  `RutMapHandle<K, V>`, `opaque`, `()`, tuples 1–8, `?T`/`Option<T>` in
  params and returns mapping to Rust `Option<T>`/`Shape::opt`; map keys
  are the admitted primitive/`boolean`/`string`/`bytes` set; nested
  options/unsupported types are macro errors) with exact handler arity
  0–8 on core and p3. Handles are `Rc`-backed, single-thread (`!Send`/
  `!Sync`), and never cross threads; decode views the SDK `Cursor`'s
  shared backing with no per-value copy and `.to_string()`/`.to_vec()` are
  the explicit owned exits. `on_opaque_drop(
  fn(u32))` hooks fire exactly once per last handle drop (unknown/0 none)
  and reset invokes them for every still-live id before clearing; a row
  panic on wasm32 uses the SDK's once-per-instance silent recording panic
  hook (host builds leave the host hook untouched and catch unwinding) and
  returns FAILED/`TrapKind::Panic` with no default panic text/backtrace,
  never a reset failure. The component validator
  (`rut-wasmcheck::validate_component_provider` with
  `WasiP3ProviderExpectations`) accepts component-model + async features
  with GC/SIMD/threads/memory64 refused, requires the exact exported
  `rut:provider/api` record/functions, and accepts only declared/granted
  imported WASI interface instances; the core-module validator remains for
  `web-wasm` only (preview1 symbol tables gone). Provider artifacts are
  built with plain cargo from `scripts/wasm-flags.env` flags (wasi
  `wasm32-wasip3` component, `web-wasm` core module) against a committed
  `Cargo.lock`; there is no `rut` CLI
  artifact-build/check command. The Rust
  host API home is `rut_host::rust` (`RustProvider`/
  `RustProviderBuilder`/`RustRow`/`RustFuture`/`RustWake`/`RustPoll`,
  with `rut_host::HostShape` shape derivation): `RustProvider::new` builds
  typed `sync_row`/`sync_generic`/`async_row`/`async_generic` rows deriving
  the shared `RowSpec`/`row_hash`/`encode_descriptor` contract (no literal
  hash escape; `module_path` is the `src/`-relative file, `type_params`
  leading TY_UINT32 shapes, inner answer shape, async answer one shape never
  a tuple; duplicate locators rejected at `build`). Rust rows cross direct
  `HostValue`/`HostOpaque`/handle values with no external ABI packet
  exchange; boundary handles are `RutStringHandle`/`RutBytesHandle`/
  `RutArrayHandle<T>`/`RutMapHandle<K, V>` (definitions in `rut-abi::refs`
  behind `alloc`, re-exported at `rut_host`/`rut_provider` crate roots;
  `HostValue::String`/`Bytes`/`Array`/`Map` carry them; `HostArgs`/`HostRet`/
  `HostShape` cover them and `[T]`/`map<K, V>` cross; no `String`/`&str`/
  `Vec<u8>`/`Vec<T>`/`HashMap` boundary types; `.to_string()`/`.to_vec()`
  are the explicit owned copies). Handles are `Rc`-backed, single-thread
  (`!Send`/`!Sync`) receiver-side snapshots; each hop builds its own
  backing and no pointer/cell/alloc crosses. Handlers/futures need only
  `'static` (no `Send`/`Sync` on closures, futures, or `Poll`
  continuations), while `RustWake` stays thread-safe
  (`Arc<dyn Fn() + Send + Sync>`) and a worker copies handles to owned
  data first. Handler/future-start/future-poll panics are confined to
  `TrapKind::Panic`, cancel/reset panics are reset failures. Opaque Rust
  payloads ride the one shared `OpaqueTable` (`HostOpaque::new<T:
  Send+Sync+'static>`, `nil`, `is_nil`, `downcast<T>`, clone/drop
  refcount, generation-bump reset releases once, stale/nil/non-payload/
  foreign/wrong-type is `Invalid`; async argument pins live for the future
  lifetime). Async Rust rows use `RustFuture::poll(&mut self, &RustWake)
  -> RustPoll::{Pending { wakeable }, Ready(Result<HostValue, Trap>),
  Cancelled}` and idempotent `cancel`; `ProviderDriver` creates the
  host-future record, eager-polls at mint, records `WakeSource::Rust` on
  `wakeable: true` (wake queues the fut id, never re-enters the guest),
  settles Ready/Cancelled through the same host-future path, and cancels/
  drops on cancel/reset. Registration is explicit and native-engine-only:
  `rut_wasmtime::Engine::builder(input).rust_provider(provider)` or
  `.rust_provider_for(package_hash, provider)` (trusted-code
  authorization; no `ProviderPolicy` allowlist/sha applies to rust);
  `CompiledRun::rust_provider_targets() -> &[RustProviderTarget { package_name,
  package_hash, row_count }]` and `EngineInput.rust_declarations:
  Vec<RustProviderDecl>` (no bytes) feed the exact-`Spec` boot join —
  missing/duplicate/ambiguous/injection/wrong-name/missing-extra-
  mismatched rows fail boot loudly naming Spec, with no fallback to
  wasi. `rut-wasmi`/`rut-wasm` expose no Rust registration API and
  never load rust; browser validates and ignores rust declarations, uses
  `web-wasm` for mixed rust + `web-wasm`, and fails loudly missing
  `web-wasm` for a rust-only demanded package. `rut run` has no
  registration door and fails boot on a rust-declared demand with the
  missing-registration error naming package/Spec/row count. The guest/
  language remains single-threaded on the engine thread; host provider
  workers and Rust futures may use OS threads and signal wakes but never
  touch guest cells or linear memory. No static host-body injection API
  (`SessionBuilder::host`/`HostPkg`/`HostRegistry`/`Package::with_hosts`/
  `pkg_fn!`/`register!` stay gone), no host-crate `ZIP`/`pkg()` doors, no
  re-entrant guest calls from providers, no string host keys/registration
  (locator-keyed host-package registration rails are gone). Gates:
  `host_key_gate.rs`, `packages_gate.rs`, `provider_abi.rs`, driver
  host/manifest/pack/identity tests (incl. `rust_provider_targets.rs`),
  host `rust_provider*.rs`, `rut-wasmtime/tests/rust_provider.rs`, CLI
  publish/install lanes, `rut-wasmi`/`rut-wasmtime`/`rut-wasm` tests.
- **The describe-then-intern law** (Law 6): a shape is described before
  it exists — `TypeComposing` is a type described out of ids already in
  hand (a leaf `TypeId`; a node one of `Array`, `Opt`, `Map`, `Tuple`,
  `Fn`, `IfaceObj`, `Future`, constructed by `array`, `opt`, `map`,
  `tuple`, `fn_`, `iface_obj`, `future`; private kinds; it nests as a
  tree). One door makes it exist: `TypeComposing::intern(self, types,
  names) -> TypeId` — leaves first, left to right, reuse-or-create
  (`TypeTable::intern`) at each node; the six makers' work lives here and
  nowhere else under `crates/rut-compiler`. `TypeComposing` renders no
  label: a row's label is derived from its `TypeKey` by the one label law
  in `keyed/label.rs` (`CompileLabels` on the compile side, `GraphLabels`
  on the Linker side), with stored labels only for `CaptureCell` and
  `Derived` rows. A call site writes the type, not the steps to it — no
  caller holds an id it only meant to wrap; `shape_at` is the free
  `shape` translation and `shape_ty` one `intern`; the annotation
  resolvers describe the node they are at and intern it. Leaves are ids;
  resolving a name to the first id stays in `resolve`/instantiate; a
  capture cell is a keyed `CaptureCell { body, binding }` row.
- **The collected-program law** (Law 7 — graph order, package imports):
  `ProgramGraph::of_manifests(table, entry_root, roots)` builds the
  package graph from the manifests — every `deps` row (and the entry
  root's `dev-deps`) is an edge to the package that answers that name,
  the prelude is every non-prelude node's virtual dependency, and a
  package cycle is C3. It returns `(graph, diags)`: C2 (an unresolvable
  manifest row) and C3 ride beside the graph; the graph gate reports
  them with each package's parse panel, the file-import cycle (C1), and
  the doubled module spellings (I4, `ModuleTree::doubled()` naming both
  module paths) before any package compiles. A node is one record `{
  pkg, deps: Vec<Spec>, compiled: Option<Box<PkgCompiledData>> }` — the
  manifest `deps` by package key, the compiled data written once
  (`store_compiled`, which asserts `"a package compiles once"`); no
  graph import field and no positional node index. A graph read is keyed
  by `Spec`: `packages`, `compiled`, `pkg_at`, `data_at`,
  `compiled_deps_of`, `entry_root`; `CompiledDeps { deps, all }` carries
  `ReachedDep { pkg, kind, data }` for the compile (deps excluding the
  prelude, in order).
  Import resolution is package-owned (`pkg/imports.rs`):
  `ImportHeads::diagnose(pkg, table, entry_root)` is the program check's
  head scan over one package's files; `ImportResolver::resolve` runs in
  `Compile::compile` after all of the package's dependencies have
  compiled and before `Compile::over`, reading the package's own loaded
  trees and each dependency's compiled `surfaces`/`decls` through the
  graph's `CompiledDeps`, and answers an `ImportIndex` of typed leaves
  (`ImportTarget::{Own, OwnNamespace, Dep}`; a `Dep` names its owner by
  `Spec`, never a graph index) — nothing later re-reads a specifier or
  turns a module path into a row. It reports I1 (unresolved head/leaf),
  I2 (unexported / wrong visibility / non-crossable const) and I3
  (cyclic re-export); a capability-gated I2 refusal happens in
  `Compile::bind_deps` from compiled data. `CompileInputs` is owned by
  the `Compile` actor via `pkg/inputs.rs`: `Reached::from_compiled`
  takes the graph's `CompiledDeps`, the root key and the `ImportIndex`
  and derives `deps` (declared direct deps), `closure` (the reference
  closure over already-compiled data's surfaces, templates and placed
  keys) and `imports`; `Compile::over` crosses them (`Reached::in_names`).
  `Walk` holds the graph as its one state (`table`, `graph`, `diags`);
  `Walk::compile` is the door (`Walk::collect(..).run()`);
  `Walk::program_check` collects every loaded package as roots and gates
  every package's heads via `ImportHeads::diagnose`; `Walk::run`
  compiles each package in topological order (`pkg_at` ->
  `compiled_deps_of` -> `Compile::compile` -> `store_compiled`) and
  links. A package with an unclean parse panel never enters a compile —
  the graph gates every package in the program's package set before any
  lane reads a tree for meaning.
- **The stage-capsule law**: state lives with the stage that touches
  it. A stage is its own TYPE with private fields — the walk
  (`graph::walk::Walk`: `table`, `graph`, `diags`), the collected graph
  (`graph::program::ProgramGraph`, with its `CompiledDeps`/`ReachedDep`
  rows), the import index and its resolvers
  (`pkg::imports::{ImportIndex, ImportResolver, ImportHeads}`), the
  package compile's inputs (`pkg::inputs::{Reached, CompileInputs}`), the
  Linker (`link::Linker`), the package name world
  (`pkg::scope::PkgScope`), the type rows
  (`pkg::state::Types`), the type shaper
  (`pkg::state::composing::TypeComposing`), the key memo
  (`pkg::state::keys::Keys`), the emit handle (`pkg::build::Build`, with
  its own code sink `ProgramCode` in the same file), the body compiler's
  capsules (`FnScope` in `pkg/body/fn_scope.rs`, `TyEnv` in `tyenv.rs`,
  `Flow` in `flow.rs`, `Recorder` in `recorder.rs`) and the private wasm
  backend's capsules (`Ctx` in `wasm/ctx.rs`, `ProgramBuilder`/`Lowerer`
  in `wasm/lower.rs`, `StaticImage` in `wasm/ctx.rs`); a capsule's
  initial state has one home, its constructor (`Walk::collect`,
  `ProgramGraph::of_manifests`, `ImportHeads::new`, `ImportResolver::new`,
  `Linker::new`, `PkgScope::new`, `Types::new`, `Build::over`,
  `Compile::over`, `ProgramCode::new`, `FnScope::new`, `Flow::at`,
  `ProgramBuilder::new`, `Ctx`) — no outside struct literal,
  no input written after construction; a loop's own state is a local;
  maps written
  in lockstep are one map of one record; a stage boundary passes a named
  record (`CompileInputs`, `CompiledDeps`, `BoundDep`, `Bound`, `HostRows`,
  `GraphOutput`, `PkgCompiledData`), and a borrowed resource is a borrow,
  never an owned field taken and handed back; nothing is write-only or
  constant and nothing carries `#[allow(dead_code)]`; a door's name says
  what it does in plain words (`Compile::bind_deps`, `Compile::declare_all`,
  `Compile::typecheck_templates` — never `ensure_*`). Plain input/output
  records stay open. `Compile` is the open actor every stage is a method
  on. `FnCompiler` carries five fields — `compile`, `fn_scope`, `env`,
  `flow`, `recorder` — the actor borrowed explicitly and the four capsules
  sealed in their own leaf files (`fn_scope` / `env` / `flow` /
  `recorder`). The wasm backend's lowering runs in its own private
  capsules (`wasm/lower.rs`, `wasm/ctx.rs`, `wasm/emit.rs`, `wasm/plan.rs`)
  over the retained typed IR; a sibling reaches state through a door,
  never a field, and `capsule_gate.rs` pins the capsule list and
  `FnCompiler`'s field list. The gate
  `crates/rut-compiler/tests/capsule_gate.rs` names a drift.
- **The body-home law**: under `pkg/body/` every concern has one home. A
  file is one concern and is named for it; a `mod.rs` is a surface; a
  dispatcher holds only its dispatch (each lane is a function in the file of
  its concern); no function exceeds 300 lines and no file 800; a concern's
  state is a capsule sealed in its own leaf file.
  `crates/rut-compiler/tests/body_home_gate.rs` names a drift.
- **The stackless-future law:** an async body is a typed-IR transform
  into a named heap state record (dynamic `init_bits` bitset),
  a generated `release(state_ptr)` thunk, and a generated poll function
  `(fut, state_ptr) -> i32` selected by a guest `br_table` through
  `rut_poll`; tasks are handles (`future_handle, owner: Root|Launched|
  InlineChild, sched, generation`), never suspended wasm stacks; there is
  no await/make-future op or frame copy. Poll statuses are `PENDING=0,
  DONE=1, FAILED=2, CANCELLED=3`; await returns
  `READY=0/PENDING=1/FAILED=2/CANCELLED=3/COLD_STARTED=4`; waiters key by
  `(owner_future, task_id, task_generation)` from the current polling
  task; the ready queue is two-level (priority FIFO for cold children/
  woken waiters ahead of unrelated tasks) and timers order by
  `(deadline, seq)` with `sleep(0)=sleep(1)`. Cancellation is a flag
  checked at poll entry/awaits/return plus detaching waiting tasks and
  waking them to a check; a cold cancelled task never runs its body;
  state release runs through the generated release thunk and cells tear
  down inline at refcount zero (no user death hook, no guest drain).
  Catchable language faults travel the runtime fault slot
  (`fault_pending`/`fault_take`/`fault_raise`/`terminal_trap`); cleanup
  faults escalate with the full trap handle; futures reject/re-raise;
  terminal traps (`OutOfFuel`/`OutOfMemory`/`ShadowStackOverflow`/wasm
  traps) hard-reset and discard guest state without running guest code.
  A `host async function` is one host row with
  `is_async: true` and answer-only inner `T` (no `HostFamily`/suffix
  rows); the provider declaration carries one `async_row!` (p3 async
  handler on the component lane, `AsyncPoll<T>` incl `Poll(continuation)`
  on core lanes), the host future record carries explicit wake sources
  (web wake / browser fetch ids / component worker `WasiComponent` /
  `Rust` / timer) and `DriveOutcome::Unwakeable` becomes a terminal
  `UnwakeablePending` reset. `async` stays sugar read only where it
  expands. Gates: compiler wasm/async/fuel tests, runtime/engine fixture
  tests (`rut-runtime`, `rut-wasmi`, `rut-wasmtime`), driver `async_*`/
  `select`/`weak`/`no_disposal` tests, `rut-wasm` envelope tests.
- **The instrumented-fuel law**: fuel is compiler/runtime `FuelTick { cost: 1 }`
  checkpoints over exported mutable i64 globals `__fuel`/`__fuel_used` —
  at every typed function entry (incl. poll functions, release thunks,
  helpers, offer adapters) and every loop-body entry on an emitted copy,
  plus runtime loop checkpoints — never a per-op tick. `__fuel < 0` is
  uncapped (telemetry still saturating at `i64::MAX`); positive `__fuel`
  decrements and calls `rut_runtime_fuel_exhausted` → unreachable on
  shortfall. `Limits { fuel: u64, cancel_fuel: u64, heap_limit_bytes:
  Option<u64> }`: `0` = uncapped for fuel/cancel, positive clamps to
  `i64::MAX`, `heap_limit_bytes: None` uncapped / `Some(0)` policy error;
  budget is per top-level invocation/session, `resume` never refuels,
  `set_fuel` is idle-only persistent, `cancel_fuel` is saved/restored
  around graceful cancel and not charged to `fuelUsed`. Exhaustion is a
  terminal trap + ordered hard reset (no fuel resume). `fuelUsed` is
  cumulative (native across calls/resets until explicit `reset`; browser
  per session with fresh `run` resetting to 0); `heapBytes` is current
  live runtime heap bytes from `rut_runtime_heap_used`. Docs/tests use
  measured checkpoint counts and valid rut syntax (no `let mut`).
- **The builtin-intrinsic law**: `StackTrace`/`Weak`/`reflect_*`/codec/
  launcher/panic rows in `builtin` lower to `rut:runtime` exports or
  inline wasm; they mint no host row/provider demand and no
  `HostKey`/`HostBindingId`. `rut-abi::runtime::IntrinsicTable` is the ONE
  canonical ABI intrinsic catalog (owner/module/leaf/runtime export/`FnSig`
  plus category `Builtin|Launcher|Reflect`, including the inline `panic`
  row with no runtime export); compiler `keyed/intrinsic.rs::IntrinsicTable`
  is only the lowering-shape/class view keyed by ABI row ids — no duplicate
  owner/leaf/export/signature list, and `wasm/mod.rs::builtin_export` is
  gone. StackTrace/Weak/reflect/codecs/panic/Future-launchers remain
  compiler/runtime intrinsics for now; the host-provider migration for
  StackTrace/Weak/codecs/panic is a documented future direction only (no
  half-host path). `rut-abi::shape` owns `Shape` node decode/limits
  (`Shape::from_nodes`, `Shape::answer_inner`, `Shape::within_node_cap`);
  `host.rs` keeps only source-AST checking/diagnostic spans and
  `wasm/ctx.rs` calls the ABI decode. `rut-abi::runtime` is the authoritative
  symbol/signature/static-data/thunk table; builtin's source declares the
  surface, the runtime implements it. The gates
  `crates/rut-compiler/tests/intrinsic_stub_sigs.rs` and
  `input_boundary_gate.rs` name a drift.
- **The reserved-NAME law** — `builtin` is a reserved BARE SPECIFIER,
  the prelude, a VIRTUAL dep (every package references it, no manifest
  row declares it). The spelling is compared in ONE home, `rut-compiler`'s
  `session` (`PackageTable::resolve_dep`, plus `is_reserved` for the
  engine-scope gate), which answers every bare specifier once as a typed
  `DepRef { pkg }`; the walk records the `DepKind` beside it on the
  `BoundDep` it builds, and every later lane asks the `kind`, never a
  string. The prelude is the MARKED engine tree
  (`PackageTable::prelude`, a derived question — no index beside the row
  map), never "whatever is loaded under the name"; the marker alone
  grants engine privilege (`intrinsic`, `__builtin_*`, gated-origin rows,
  and the engine-identity `HostKey::builtin` spelling); the reserved NAME
  is verified only where bytes are visible — the driver's compose door
  adopts or refuses. A gated export row names
  its capability
  (`gated: Some(key)`); the importing package's own manifest answers
  (`Builtin::declares`) and the message renders from the key.
- **The one-spelling law**: a name another package declares — an
  imported function, const, type, interface, enum, inherent-method row,
  generic function or dep module — is FOREIGN, one word, everywhere: the identifiers
  (`PkgScope`'s `foreign_fns`, `ForeignFn`, `compile_foreign_call`), the
  file names (`state/foreigns.rs`, `call/foreign.rs`), the prose, the tests
  and the book. The vocabulary was named after the retired `extern`
  keyword; that spelling now names nothing — it survives only where the
  text's subject is the WORD itself (Rust's own `extern "abi"` and the
  lexer-history pins that keep the word an ordinary rut identifier).
  The gate `crates/rut-compiler/tests/one_spelling_gate.rs` names a
  drift.
- **The parsed-once law**: a file is parsed ONCE, when its package is
  constructed in the package model. The package model owns the parsed
  source — `ParsedModule { module_path, doc }` rows plus the package
  `Interner`, parsed with `Doc::parse` in
  `rut-driver/src/package/module.rs`; the compiler never parses. The
  compile entry is `Compiler::compile<'a, P: PackageInput>(&'a [P],
  &Spec) -> Compilation` (static dispatch, `input.rs` defines the one
  `PackageInput` trait: `spec`, `modules`, `names`, `deps`, `dev_deps`,
  `capabilities`, `declared_by`, `engine_builtin`); there is no
  `StagedPkg`, no `ModuleSource`, no builder storage. `Pkg<'a>` is a
  transient projection borrowing `&'a Doc`/`&'a Interner` plus the
  owned module tree and `Spec`; `PkgFiles<'a>` borrows the docs, row 0
  the root `src/index.rut` (`Pkg::load` sorts by
  `name_of(module_path)` and asserts the root first), the module tree
  laid from the same rows — and every lane (the program check, the walk,
  the script, the host rows) READS that borrowed map. Each file's own
  item list is the declaration index: nothing copies it and nothing is
  built from it (`PkgFiles::items` is the one door; the
  tree-is-the-index law). The package's error panel is its files' panels
  in file order. Each package owns its name table (the model's
  `PackageData.names`); a compile copies it and lends it to its stages
  as `&mut`, so the doors that intern take it as a parameter. File
  geometry lives in each module file's own `Doc` — `ModuleTree` keeps
  only the module-path/name and visibility laws. A package key is
  `rut_compiler::Spec` — a package's validated name and the fingerprint of
  its files (`rut.jsonc` + `src/**`), computed and validated by the package
  model at every load lane and constructed through `Spec::new`; the
  package model also owns the parsed `Manifest`, parsed `Version`/
  `VersionRequest` values, identity strings (`parse_spec`/`parse_identity`/
  `DEPS_DIR`/`BadSpec`) and provider declarations; the compiler has no
  manifest/identity/version parser or validator. The key is carried typed
  through the session, the graph and the checker; a
  name resolves to a package when exactly one content claims it; the
  IR's owner fields stay text (the key's spelling). No lane joins,
  copies, or re-parses a file's text: `rut-compiler/src` contains no
  `Doc::parse` call and no staging call; the gate
  `crates/rut-compiler/tests/parse_once_gate.rs` names a drift (and
  `input_boundary_gate.rs` pins the trait/parse home), while the package
  model's source is the only driver parse home
  (`crates/rut-compiler/tests/input_boundary_gate.rs`). A
  package with an unclean parse panel never enters a compile — the graph
  gates every package in the program's package set before any lane reads
  a tree for meaning. Diagnostics render off the parsed view the same way —
  a diag is born keyed (`PkgFiles::diag`; the map keys the parse rows)
  and `diag_file` spells its file string with the package's LABEL — its
  name while unique in the session, its package key otherwise
  (`PackageTable::label`) — as `label` for a root file, `label/<name>`
  for a child (the module path's stem) — no rebase; the compiler returns
  structured `PackageDiag` rows (file label, span, kind, message), and
  the driver `CompiledRun` owns `render_diags` against its own loaded
  source map (`sources`, built from the package model's labels and docs),
  `ast_json` from the root `Doc`, and `dump` from `Emitted` metadata, so
  no caller keeps a source map to label a diag. The compose door moves
  what it loads (`Session::builder().bundle(bundle)` takes the program by
  value — `Bundle::into_walk`), and `CompiledRun` keeps the source map
  beside the compiled artifact: a run is composed, never assembled.
- **The package-pipeline law**: a package's compile is ONE ordered list
  of named stages — `Compile::compile`/`Compile::run`/`Compile::schedule`
  (`pkg/pipeline.rs`) is the only place the order lives; no stage calls
  another, and every stage is a method on `Compile` (the open actor —
  there is no `PkgCompiler`). The schedule is `Compile::lay_hosts` →
  `Compile::bind_deps` → `Compile::check_bound` → `Compile::declare_all`
  → `Compile::typecheck_own` → `Compile::typecheck_templates` →
  `Compile::lower_bodies(Published)` → `Compile::build_vtables` →
  `build.record_offers` → `Compile::mint_rows`
  → `Compile::lower_bodies(Private)` → `Compile::enumerate_closed_unions`
  → `Compile::build_vtables` → `Compile::snapshot`; a stage reads only
  what earlier stages handed it as a named record (`CompileInputs`,
  `HostRows`, `Bound`, `GraphOutput`, `PkgCompiledData`) and answers what
  later stages read; its working state dies with it. `Compile::over` is
  the actor's one constructor; it owns `PkgScope`, `Types`, `Build`
  (`pkg/build.rs`; `Build` absorbs the program code sink `ProgramCode`),
  the `Interner` (a copy of the package's table) and re-mints its reached
  owners through `Reached::in_names` — the crossing — before the first
  stage. `Compile::compile` first resolves the package's own imports
  (`ImportResolver::resolve`) and derives `Reached` from the graph's
  `CompiledDeps` (`Reached::from_compiled`), then constructs the actor
  through `Compile::over`; the schedule below is unchanged.
  `Compile::mint_rows` is the export seam's write half (it writes
  `Compile.surfaces`); `Compile::snapshot` is the compile's one read half
  (`PkgCompiledData`); `exports::finish` and the old export snapshot are
  gone. Bodies compile in two bands — published before the seam and
  private after it — and `Compile::enumerate_closed_unions` runs before
  the last `Compile::build_vtables` pass. `Compile::typecheck_templates`
  records the template closure; a specialization is retained where asked;
  no template row or template body rides the emitted artifact. The package's
  diagnostics are ONE list (`build.diags`): a stage answers `TcResult`,
  the list stops the pipeline, and a program leaves only with the list
  empty. `Compile::stop_on_diags` runs after each fallible stage; no
  function in the pipeline's stage files exceeds 300 lines. The gate
  `crates/rut-compiler/tests/pkg_pipeline_gate.rs` names a drift.
- **The stage-actor law**: a verb lives on the actor that owns the state
  it drives. `Walk` (`graph/walk.rs`) is the walk's actor:
  `Walk::compile` is the door, `Walk::collect` the constructor, `run(self)`
  the verb; `Compile<'a>` (`pkg/mod.rs`) is the package compile's open
  actor — it owns `inputs`, `scope`, `types`, `names`, `hosts`, `build`,
  the walk position (`owner`, `owner_module`, `body`; `Compile::in_owner`
  is the one save/restore door) and the answers later stages read
  (`bound`, `surfaces`) BY VALUE for the whole run; every stage verb is a
  method on it (`Compile::lay_hosts`, `Compile::bind_deps`,
  `Compile::check_bound`, `Compile::declare_all`, `Compile::typecheck_own`,
  `Compile::typecheck_templates`, `Compile::lower_bodies`,
  `Compile::build_vtables`, `Compile::mint_rows`,
  `Compile::enumerate_closed_unions`, `Compile::snapshot`,
  `Compile::specialize`, `Compile::body_fid`, `Compile::lower_body`,
  `Compile::place`). A stage is never a free function taking the tables as
  a bundle; a free function is a pure helper taking no `Compile` and at
  most one compile table. No `impl T` method takes the real subject as its
  first parameter (`Types::place(ctx, ..)` is gone — `self` is the
  subject). `Compile` itself is a parameter only on the six doors on
  another type that store or drive it (`FnCompiler::new`/`compile`/
  `field_init_ir`, `TyEnv::new`, `Lowerer::new`, `PlaceError::record`);
  `Compile`'s fields are `pub(crate)` and the capsules it holds stay
  sealed. The package's pre-actor work lives in `Compile::compile`:
  `ImportResolver::resolve` (a capsule in `pkg/imports.rs`, never an
  actor, taking no `Compile`) resolves the package's imports and
  `Reached::from_compiled` derives its inputs before `Compile::over`
  builds the actor. The name world is written only by its two writers
  (`bind.rs` and `declare/**`); every other stage reads `&self.scope`.
  The actor's retired shapes (`WalkData`, `PlaceCtx`, `AskCtx`,
  `TypeAsker`, `RunOut`, `SnapshotInputs`, `MintRows`, `compile_pkgs`)
  are gone with no alias or compatibility wrapper. The gate
  `crates/rut-compiler/tests/actor_gate.rs` names a drift.
- **The stage-tree law**: the source tree IS the pipeline. A directory
  is one stage or one state owner, named for what it does today — never
  for a retired phase; `mod.rs` is a surface (module decls, re-exports,
  the primary type); a record or a message lives with the stage that
  produces it and its consumers import it. One package's compile is one
  tree, `pkg/`: `pipeline` is the schedule; `bind`, `bodies`, `roots`,
  `exports`, `templates`, `typecheck`, `data`, `label` are the stage
  files; `build` is the emit handle and code sink (`ProgramCode`);
  `mono` holds the dispatch-table fills (`build_vtables`; no
  instantiation queue — specializations lower where they are asked
  through `Compile::specialize`);
  `declare/` and `resolve/` are the declaration and resolution stages;
  `state/` keeps the checker's type tables, one owner per file (`mod.rs`,
  `types.rs`, `conformance.rs`, `composing.rs`, `keys.rs`); `body/` is
  the per-function compiler (its files, functions and capsules are the
  body-home law's; `body_home_gate.rs` owns its inventory); `lower/`
  retains typed IR bodies and placement (`place.rs` is the crossing and
  placement door). The graph is `graph/` — `program.rs`, `walk.rs`; the
  package's import resolution and compile inputs live in `pkg/imports.rs`
  and `pkg/inputs.rs`; `session/` loads the packages; `keyed/` holds the
  key algebra, compiled data and label law; `link/` holds the Linker;
  `wasm/` is the private structured core-wasm backend (`emit.rs`,
  `lower.rs`, `ctx.rs`, `plan.rs`, `captures.rs`; `Emitted` lives at
  `wasm/mod.rs`, and the driver's `run/dump.rs` formats the dump
  summary). Nothing under `state/` imports
  a stage module or names a stage function — the body compiler lives in
  `body/`, the dispatch-table driver in `mono.rs`, and `templates.rs`
  lowers specializations where they are asked; a move changes no field's
  visibility (a private field's users stay descendants of the module
  that defines the struct). The gate
  `crates/rut-compiler/tests/stage_tree_gate.rs` names a drift.
- **One caret, one answer**: the editor classifies a caret exactly
  once — `resolve::cursor` derives the `Cursor`; `resolve::walk::resolve`
  walks it to declarations answering the typed `resolve::Def`; a
  feature (hover, definition, references) classifies, resolves, and
  renders — it never walks on its own.
- **Downward only**: the crate layers point one way — `lib`/`actor` →
  `session` → `load`/`feature` → `resolve` → `world` → `doc` →
  (`rut-ast`), with `world` allowed to call the shared
  laws in `rut-compiler`/`rut-driver`. A lower layer never names a higher
  one:
  ```text
  src/
  ├── lib.rs, env.rs        public surface
  ├── actor/                event loop, defer queue, wire
  ├── session.rs            one method per request
  ├── load/                 dep walk, manifest and lock bridge, builtin tree
  ├── feature/              analysis, check, hover, definition, references, completion/, signature_help, inlay
  ├── resolve/              cursor, def, walk, scope, exports, member, imports, pkg, ty_infer
  ├── world/                World, File, Stamp, Lane, FileId, DeclMap, views/, ty.rs
  └── doc/                  Document, classifier, symbols, line index
  ```

## Crates: ABI ← host ← engines; one runtime, two engines

The engine stack is a one-way crate matrix (the structured core-wasm law):

- `rut-abi` depends on none (no_std, alloc-free by default; the
  non-default `alloc` feature enables `rut_abi::refs` with the four
  shared boundary handles): the ONE home for
  `Shape` + leaf ids (including `Node::Array`/`Node::Map`, tags 4/5),
  normalized packet/trap-packet formats and status
  enums, provider core ABI signatures/result blocks/descriptor framing/
  `ProviderKind`, the `rut:provider@1.0.0` WIT contract
  (`crates/rut-abi/wit/rut-provider.wit`), capability catalog v2 (WASI 0.3
  component package groups `wasi:cli|clocks|random|filesystem|sockets|
  http` + browser console/fetch tables; preview1 allowlists gone), runtime
  symbol/static-data/thunk/layout/builtin-export schemas, hash helpers.
- `rut-wasmcheck` depends on `rut-abi` + `wasmparser` (wasm32-clean): the
  ONE validator (features, start-section refusal, import/export
  allowlists, memory/table limits, thunk signatures, table bounds,
  static-data headers, result blocks; core-module validation for runtime/
  guest/`web-wasm`, and component validation
  `validate_component_provider(bytes, &WasiP3ProviderExpectations)` for
  WASI 0.3 providers: component-model + async enabled, GC/SIMD/threads/
  memory64 refused, exact exported `rut:provider/api` record/functions,
  only declared+granted WASI interface imports). It owns the portable
  feature allowlist constants, static-data schema validation,
  result-block validation, and the core-provider export table/API-export
  predicate. Engines, pack/load, the
  runtime artifact lane, and compiler test lanes call it; no crate
  re-implements parsing.
- `rut-runtime` depends on `rut-abi`: `#![no_std]` runtime core +
  `glue.wat` + committed `artifacts/rut_runtime.wasm`
  (`scripts/build-runtime-wasm.sh`; feature `embed` gates only the
  include_bytes). It owns the heap/value/future/task/clock/fault/
  opaque/builtin-intrinsic/launcher exports over the shared Memory +
  funcref Table, the exported mutable i64 globals `__fuel`/`__fuel_used`,
  and `rut_runtime_fuel_exhausted`; value death tears cells down inline
  at refcount zero (weak watchers nulled first, then the iterative
  field worklist; no user hook or guest drain); runtime loops carry the
  same fuel checkpoint (`docs/src/reference/engine.md`).
- `rut-provider` depends on `rut-abi` (+ its `alloc` feature;
  target-gated `wit-bindgen`/`wasip3` for the component lane): the
  provider-author SDK (explicit imports, no prelude; `provider!`/
  `sync_row!`/`async_row!`/`opaque`/capability `console`/`fetch`/`Wire`;
  handles re-exported from `rut_abi::refs`; `Cursor` owns a shared
  `Rc`-backed backing buffer, `from_vec` moves args without copying);
  target-specific expansion: core C-ABI exports for `web-wasm`
  (`AsyncPoll<T>` incl single-thread `Poll` continuation, fetch helper)
  and `rut:provider/api` component exports for `wasm32-wasip3`
  (`async_row!` async-handler form); no engine or driver deps; no
  preview1 code.
- `rut-host` depends on `rut-abi` (+ its `alloc` feature + validation
  helpers; wasm32-clean): neutral
  `EngineInput`/offer/demand/provider-record records,
  `HostValue` (handle-backed `String`/`Bytes`/`Array`/`Map`)/`HostOpaque`/
  `Rut*Handle` re-exports/`HostArgs`/`HostRet`/`HostShape`/`Trap`,
  `handle_host_row(binding_id, args_bytes: Vec<u8>)`, `ProviderPolicy`,
  `ProviderDriver` (normalized `ProviderOutcome` seam — core adapters
  decode/free their own result blocks, component adapter returns
  canonical-ABI values — async host futures with `WakeSource::
  WasiComponent`, result tokens, opaque table, ordered reset),
  `HostEngine`/`HostCore` turn driver, `CapabilityHost`/output capture. No
  fs/dlopen/js_sys. Policy is the one home (catalog v2, default grants
  cli/clocks/random/http): filesystem requires `preopen`/grant, sockets
  explicit `grant_wasi_capability`; no native provider allowlist exists;
  `set_browser_grants` applies catalog v2 browser
  capabilities only to mounted web-wasm packages whose manifest declares
  them.
- `rut-wasmi` depends on `wasmi` (pinned) + `rut-abi`/`rut-host`/
  `rut-runtime(embed)`/`rut-wasmcheck`: the browser engine adapters
  (Store/Memory/Table, runtime+guest linking, feature/start validation,
  web-wasm core-module provider adapter only, task drive/traps/reset/
  fuel/heap) — native fixture tests too; no wasi component support.
- `rut-wasmtime` depends on `wasmtime` (JIT default) + `wasmtime-wasi`
  (p3) + `wasmtime-wasi-http` (p3) + the same: native engine adapters
  selecting `wasi` + explicit in-process `rust` only (no native provider
  loader; WASI 0.3 component provider adapter `ComponentProviderInstance`
  with component-model-async host worker, p3 WASI linker +
  outgoing-handler gated by the `wasi:http` grant, preopens, captured
  stdio, normalized outcomes/`WakeSource::WasiComponent`; task
  drive/traps/reset/fuel/heap); preview1 loader gone.
- `rut-ast` depends on nothing/shared primitives: the frontend grammar and
  tree plus the name table (`sym`/`Interner`/`IdentId`); no executables,
  no `Shape` duplicate (Shape lives in `rut-abi`).
- `rut-compiler` depends on `rut-ast`, `rut-abi` and `wasm-encoder`:
  front end over rut-ast, its private compiled-language vocabulary
  (`vocab/`: `Name`, types, ops, primitives, linkage)
  and minimal package key `Spec` (`Spec::new`/`pkg`/`hash`/`Display`),
  typed IR, templates, private Linker, private `wasm/` backend,
  `Emitted`/`OfferSig`/`HostDemandRow`/`EmitError`, fed only
  `PackageInput` facts from the package model (`PackageDiag` rows,
  structured diagnostics). No `Manifest`, version/identity parser or
  validator, provider declarations or identity strings live here — the
  package model (`rut-driver`'s `package::manifest`/`package::identity`)
  owns them. `rut-wasmcheck` is a test-only dev-dependency for
  emitted-guest validation; engines validate emitted artifacts at boot
  and compiler production emission never does. PURE library: no
  fs/paths/net/env/engine/host deps, no wasm-bindgen; typed IR is the only
  semantic IR (no executable op-stream artifact).
- `rut-driver` depends on `rut-compiler`/`rut-ast`/`rut-abi`/`rut-host`:
  manifest grammar/pack/Bundle/`Session`/`CompiledRun` (source-only;
  `CompiledRun::{diags,render_diags,ast_json,dump,provider_targets,
  into_engine_input}`; provider records keyed exact `Spec`); no host
  injection rails.
- `rut-wasm` depends on `rut-compiler`/`rut-driver`/`rut-host`/
  `rut-wasmi`/`rut-abi`/`rut-runtime(embed)` + wasm-bindgen: the ONLY
  runtime/engine wasm-bindgen face (`RutEngine`); `rut-lsp-wasm` is the
  separate LSP face. `rut-native` sits beside the driver (fs/depot/
  packer/HTTP walk/`pack_dir`/`embed_zip`/`dir_pkgs`/`rut_home`).
  `rut-testkit` holds dev/test scaffolding plus fixture
  provider packages under `tests/data/provider-fixtures/*/` and the
  shared `rut-fixture-behavior` helper crate.

**The runtime/glue laws** (`docs/src/reference/engine.md`): engine-created
one Memory + one funcref Table per session; guest imports
`rut:memory.memory`/`rut:table.table`/`rut:runtime` + uniform
`h{:08x}(args_ptr,args_len)->i32` host rows; guest active element
segments fill `0..table_size`; runtime glue defines `__fuel`/`__fuel_used`
and `rut_runtime_fuel_exhausted`; layout regions below
`STATIC_BASE=0x400000` (512 KiB stack with guard, runtime data, 16 KiB
shadow stack, fixed trap scratch/slot, guest static data, heap); heap
pages follow `heap_start = align_up(static_end,16)` + 256 KiB initial +
`heap_limit_bytes` cap (2 GiB/32768-page clamp); the static pool is
immutable `string` literals + descriptors only (immortal; weak→nil);
static type descriptors are 60 bytes with release thunk index at offset
56 and no disposal slot; value death tears down inline at refcount zero
(weak watchers nulled first, then the iterative field/array/map/opaque/
closure worklist — no user code runs and no guest drain exists); host
opaque payload drops are flushed by `flush_drops` at offer/drive
boundaries, and async release thunks plus `__rut_call_thunk1` remain;
catchable faults use the runtime fault slot (take/clear/cleanup/
re-escalate with the full trap handle); terminal traps (`OutOfFuel`/
`OutOfMemory`/`ShadowStackOverflow`/host wasm trap) encode bounded
`TrapPacket`s into fixed scratch and hard-reset (guest cells are
discarded with the Store/Memory/Table; no user hook runs); reset bumps
the `OpaqueTable` generation as sole release authority and drops
remaining handles/providers once. Provider selection/binding/state lives
in `ProviderDriver` (`rut-host`); engines supply only adapters. `Shape` and
all wire tables have ONE home (`rut-abi`); no crate re-implements them.
The block law still holds (refcounted blocks, COW append, flat primitive
element runs, no interior pointers).

**The single-threaded-language law** (choice B — only the rut language itself is single-threaded):
A rut program executes as one guest task on one engine-owned thread: one
linear memory, one funcref table, one runtime stack, one guest thread of
control; futures/tasks are cooperative interleaving on that thread, never
parallel execution. The language/compiler/guest-wasm contract exposes no
threads, shared memory, atomics, spawn/join, or parallel-loop surface, and
guest artifacts stay within the portable feature allowlist that excludes
wasm threads. Host-side work MAY run on OS worker threads — host provider
workers, the WASI component adapter's host worker, browser prompt
callbacks, embedder code — but host threads never read/write guest cells or
linear memory and cross into the guest only through host-future records,
wake callbacks, result tokens, and the engine's single driving thread. The
single-threaded boundary is the **language/guest contract**, not a ban on
host implementation threads.

**The stackless-future/fuel laws**: async bodies are typed-IR transforms
into a named state record (dynamic `init_bits`), a generated release
thunk, and a generated poll function selected by `br_table`; tasks are
handles (no suspended wasm stack); the ready queue is two-level priority
(cold children/woken waiters) ahead of unrelated tasks; waiter keys use
current-task generations; cancellation is a flag checked at poll entry/
awaits/return plus detach/wake; dropped state tears down inline through
its release thunk (no guest drain); catchable faults reject futures;
host async rows settle via host-future records.
Fuel is compiler/runtime `FuelTick` checkpoints over exported i64 globals,
`0`/`-1` = uncapped, positive clamps to `i64::MAX`, per-session budget,
`set_fuel` idle-only renewal, `cancel_fuel` save/restore for graceful
cancel, `resume` never refuels; exhaustion is a terminal trap + reset. No
per-op tick, no fuel resume, no wasmi internal fuel meter. Gates:
`rut-abi`/`rut-runtime` tests, compiler wasm/fuel/async tests, engine
fixture tests, driver async/weak/no-disposal tests, CLI dump/book blocks,
`rut-wasm` envelope tests, demo smoke/e2e.

**The browser outer-module law** (`docs/src/reference/browser.md`):
`rut-wasm` is the ONLY runtime/engine wasm-bindgen crate; it embeds
compiler+driver+host+wasmi+runtime artifact+fixed provider-bearing package
zips (`build.rs` `embed_zip` over `pkgs/{ink,http,flow,json}/rut`), runs
runtime+guest inside wasmi Stores, executes only selected manifest
`web-wasm` providers in their own Stores with catalog v2 browser
capability imports (`browser:console`/`browser:fetch`) implemented by
`rut-wasm`'s `CapabilityHost` (browser web-sys/js-sys + unconditional
`HeadlessCapabilityHost` non-wasm default; mocks in `tests/common/`), and
exposes the pinned synchronous `RutEngine` API/JSON
envelopes (`CompileResult`, `RunResult`, `mount_package`,
`set_capabilities`, `set_wake`, `run`/`resume`/`abandon`). Shared wasmi
state is `Send+Sync+'static` `Arc<Mutex>`/Store data with split locks; JS
wake callbacks live in the outer handle slot, never in closures. Clock is
`Date.now` epoch fed at start and before final drive; wake schedules a
later `resume()`, never synchronous re-entry. `kind:"rust"` declarations
are validated and ignored in the browser, which exposes no Rust
registration API: a mixed rust + `web-wasm` package selects `web-wasm`;
a package whose demands are covered only by rust fails browser boot
loudly missing a `web-wasm` provider. The demo's LSP dependency
pins are LSP-analysis-only; runnable packages are the fixed embedded
provider-bearing zips or `mount_package` zips. `rut-wasm`'s envelope
tests + demo typecheck/smoke/self-serving `e2e-browser.mjs` gate it.

## Packages: `pkgs/<name>/rut` — the provider-artifact law

`pkgs/` is the repo's ONE user-package home. A package is one directory
named by the package (`ink` → `pkgs/ink/`) whose `rut/` is an ordinary
package directory. A package whose rut source declares `host function`
rows either declares its implementations as package-local **provider
artifacts** in `host.providers` (committed under `rut/host/<channel>/…`)
with the provider source crate (`rut-<name>`) beside it —
`pkgs/<name>/host/` for repo packages (existing convention), or
`<package-dir>/provider/` for any other package directory
(examples/fixtures) — or declares the declaration-only in-process row
`{ "kind": "rust", "abi": 1 }` whose Rust code the embedding binary
supplies via `rut_host::rust::RustProvider` (no artifact file, no
artifact bytes, no provider crate shipped in the package zip). `ink` and
`http` carry rows, provider crates, and committed artifacts — portable
WASI 0.3 components + `web-wasm` for both (`wasi:cli`/`clocks`/`random`
for ink; `wasi:http`/`cli`/`clocks`/`random` for http); `flow`, `json`,
`sse` are pure rut — `rut/` alone, no crate, no artifacts. The `rust-host`
fixture and `examples/rust-embed-host` show a `rust` row's package +
companion Rust provider crate layout.

- **The layout**: `rut.jsonc` names itself (`"name"` = directory) with
  `"version"` = root `Cargo.toml` `[workspace.package] version`
  (lockstep), plus `src/`. `pkgs/<name>/rut` is the ONE address of a
  row's source; inter-package `path` rows point into the sibling's rut
  half (`"../../http/rut"`). External provider artifacts live ONLY inside
  the package under the exact channel dirs (`host/wasi/wasm32-wasip3/…`,
  `host/web-wasm/…`) and are declared in
  `host.providers` with `kind`/`target`/`artifact`/`abi`/`imports` (no
  `entry`; catalog v2 imports: WASI 0.3 package groups for `wasi` rows,
  browser groups for `web-wasm`). `host/native` is only a refusal channel
  for leftover files — never a load path; any file there refuses at
  pack/load. A
  `{ "kind": "rust", "abi": 1 }` row is a pure declaration:
  no `target`/`artifact`/`imports`/unknown fields, no file under `host/`
  (`host/rust/` is not a channel and any file there refuses), no
  `provider.lock.json` entry, and rust may coexist only with `web-wasm`
  (never `wasi`). Source crates for external artifacts use the
  provider SDK (`rut-provider`) and are built with plain cargo: `wasi`
  target `wasm32-wasip3` with `RUT_PROVIDER_WASIP3_RUSTFLAGS`, output under
  `host/wasi/wasm32-wasip3/<pkg>.wasi.wasm`; `web-wasm` target
  `wasm32-unknown-unknown` with `RUT_PROVIDER_RUSTFLAGS`, output under
  `host/web-wasm/<pkg>.web.wasm` — all with the pinned stable 1.100.0
  toolchain (`scripts/preflight-toolchains.sh` installs both targets) and a
  committed `Cargo.lock` (`cargo generate-lockfile` first when absent).
  The `rut` CLI has no provider-artifact build/check subcommand; validation
  is manifest row grammar, pack channel/regular-file gates,
  `rut-wasmcheck` at boot (`validate_component_provider` against the
  manifest's declared imports for `wasi`, core-module validation for
  `web-wasm`), and the boot row join. Root `provider.lock.json` is the
  committed artifact ledger (version 1, `artifacts[]` with `package`,
  `spec_hash`, `kind`, `target`, `artifact_path`, `sha256`, `recipe`;
  no `native` or `rust` entries — either refuses loudly), maintained by
  that documented cargo recipe, not rewritten by a CLI. CI rebuilds via
  the direct cargo steps and asserts
  `git diff --exit-code -- "$pkg/host" provider.lock.json`.
- **The engine-surface home law**: `builtin` is NOT a `pkgs/` row. Its
  source tree lives at `crates/rut-driver/builtin/` (`rut.jsonc` + `src/`),
  embedded by the driver (`BUILTIN_FILES`), mirrored by CLI/LSP, and
  auto-mounted into every package compile. It never has a crate/provider;
  its host-backed builtin rows lower to `rut:runtime` calls, and its
  intrinsic/launcher/codec rows lower to runtime exports/inline wasm.
- **The artifact is the zip**: `rut pack pkgs/<name>/rut` answers the
  source zip (manifest + `src/` + declared external `host/…` provider
  files + embedded `deps/`), what `rut publish` uploads and every
  embedded zip uses. The ONE packer is `rut_native::pack_dir`; its
  build-time door is `rut_native::embed_zip(dir, name)`. Pure-rut zips are
  byte-identical; external provider bytes join `Spec`/identity/zip
  digest; a `kind:"rust"` declaration adds no file/bytes and contributes
  through manifest bytes only (still keeping the declaration on pack/
  publish/install roundtrip). No hand-kept embed list and no second
  packer.
- **Mounting is source** (no package-crate `ZIP`/`pkg()` doors and no
  builder injection lanes for hosts): a program's manifest names
  packages; an embedder walks/packs/parses them with `Bundle::parse`;
  `CompiledRun::provider_targets()` + `ProviderPolicy` bind external
  artifacts; `CompiledRun::rust_provider_targets()` (exact `package_hash`/
  `row_count`) + the native engine's
  `rut_wasmtime::Engine::builder(input).rust_provider/.rust_provider_for`
  bind `kind:"rust"` declarations
  (`rut-wasmi`/`rut-wasm` expose none; browser ignores rust, uses
  `web-wasm` when mixed, and fails missing `web-wasm` when only rust
  covers demands; CLI `run` fails boot missing registration).
  `ProviderDriver` validates descriptor rows (external) or provider rows
  one-for-one against compiled demands by exact `Spec`, reporting every
  missing/extra row with package Spec/kind/target, demand locator,
  row_hash/type_params/is_async (never a count-only row error). A host with no
  filesystem (the playground `rut-wasm`, the bench probe) embeds package
  zips in its own `build.rs` through `embed_zip` and reads them with
  `include_bytes!`; a test takes a repo package's zip through
  `rut_testkit::package_zip(name)`.
- **No path reaches; no second home**: no production `src/` line finds a
  package by a tree path; tree-path reach lives in BUILD scripts only via
  `embed_zip`. A test may read a package file as fixture text, take its
  zip via `rut_testkit::package_zip`, or spell `pkgs/<name>/rut` as a
  consumer manifest's `path` row; it never packs/walks a package dir by
  its own path. Fixture packages/providers live under
  `crates/rut-testkit/tests/data/provider-fixtures/<pkg>/` (package root
  `rut.jsonc` + `src/`, with any provider source crate under `provider/`;
  the `rust-host` fixture declares `{ "kind": "rust", "abi": 1 }` with
  no artifact channel and its provider crate lives beside it).
- **Shipping**: engine crates and provider source crates ship as git
  dependencies; packages publish as source zips through the registry
  (external provider artifacts included; `kind:"rust"` declarations ride
  manifest bytes only; pure-rut zips unchanged).
- **The gates**: `crates/rut-testkit/tests/packages_gate.rs` (layout,
  embedded bytes == packer bytes, no-path-reach, embed door, retired
  vocabulary, rust declaration accept/refuse), `test_home_gate` (walks
  every crate `src/` + provider crates), root `provider.lock.json`
  validation.

## Source-only program law: one artifact, source compiles

The source zip is the ONLY package artifact. A program — in the tree, in
the store, on the wire — is source: `rut pack <dir>` writes one
deterministic zip (`rut.jsonc` + `src/` + declared provider files under
`host/…` + the whole closure under `deps/<name>@<fp16>/` with its rows
rewritten to point inside), `rut run` accepts a directory or that `.zip`
and compiles it in-process (there is no run cache), and the store keeps
`artifact.zip` under the bare `<name>@<pin16>` address (meta
`format_version` 2). The source-only law is amended only for manifest-
declared external provider artifacts (opaque provider binaries under the
exact channel dirs: WASI 0.3 components, `web-wasm` core modules) — a
`{ "kind": "rust", "abi": 1 }` row is a
manifest declaration with no artifact file/bytes and the embedding Rust
supplies the rows in-process — never compiled guest wasm output and never
package JS glue. There is no compiled wire, no `.rutbundle`, no `.rutc`,
and no symbol sidecar — no tool loads compiled guest bytes; the driver's
ONE load door is `rut_driver::Bundle::parse` over a source zip. Do not
reintroduce a compiled guest lane: new behavior goes through the source
zip (see `docs/src/reference/source-zip.md`).

## Browser drives: use `agent-browser`, not hand-rolled WebDriver

When a task needs a REAL browser (driving the demo playground, verifying
a tunnel URL, the demo's self-serving browser e2e, any "open it and
check" acceptance):

1. **`agent-browser` is installed** (`/usr/local/bin/agent-browser`) and
   is the default. It is headless, needs no desktop app, and takes
   plain commands:

   ```sh
   agent-browser open <url>        # navigate
   agent-browser snapshot          # a11y tree with @eN refs (ALWAYS refetch after nav/changes)
   agent-browser click @e3         # click / fill @e2 "text" / press Enter / find "text"
   agent-browser screenshot out.png
   ```

2. The session's `browser.*` MCP tools (desktop bridge) may report
   `[browser.disconnected]` in headless/batch sessions. That is NOT a
   reason to fall back to hand-rolled WebDriver plumbing — `agent-browser`
   works there.

3. Last resorts, in order:
   - the repo's own gates: `cd demo && npm run smoke` (headless, no
     browser) and `cd demo && node scripts/e2e-browser.mjs` (the
     self-serving `agent-browser` page e2e);
   - raw geckodriver + headless Firefox via WebDriver HTTP only when
     EXTENDING those gates, not for ad-hoc drives.

### Practical notes

- The wasm pages boot asynchronously: the playground probes
  `GET /rut.wasm`. Over a tunnel that is a few seconds — poll/snapshot
  again instead of declaring the page broken on the first empty tree.
  Runnable packages (`ink`, `http`, `flow`, `json`) are fixed
  provider-bearing zips embedded in `rut-wasm/build.rs`; the demo's LSP
  dependency pins (in `demo/src/lsp/`) are LSP-analysis-only — the LSP
  mounts them after fetching, and completion/check light up when the
  deps panel says `mounted`, so wait for that row before judging an
  `import {` probe.
- Live demo lanes (rf. the README): `demo/scripts/dev-channel.mjs`
  serves the page on localhost and prints a throwaway
  `https://<random>.trycloudflare.com` URL; `agent-browser` can drive
  that public URL directly, which is the closest thing to what the
  room will see.
- Deployed target: `cd demo && npm run deploy` ships the playground to
  Cloudflare Pages (production from `main`):
  <https://playground.rut.hpp2334.com>.

## Package publishing (release → `rut publish`)

The law: packages ship as SOURCE ZIPS published per package version to
the package registry at immutable `<name>@v<version>` GitHub Releases. A
publishable manifest declares `name` and `version` (strict canonical
`x.y.z` — three non-negative integers in `0..=4294967295`, no leading
zeros); every `pkgs/*/rut/rut.jsonc` carries its package version (this
naturally excludes `builtin`, whose source tree at
`crates/rut-driver/builtin/` has no crate and no publish row).

The release workflow `.github/workflows/publish-package.yml` runs on
`release: [published]` with `contents: read` and `id-token: write`:

1. Resolves the package directory `pkgs/<name>/rut` from `$GITHUB_REF_NAME`
   (`<name>@v<version>`).
2. Pins stable `1.100.0` + the wasm32 targets, **builds `rut` first**,
   rebuilds the package's declared `wasi`/`web-wasm` provider artifacts
   with the direct cargo recipes/flags, copies them to their channel
   paths, asserts
   `git diff --exit-code -- "$pkg/host" provider.lock.json`, and mints a
   GitHub OIDC token whose audience is the repository variable
   `REGISTRY_ORIGIN`.
3. Runs `RUT_OIDC_TOKEN=<token> rut publish pkgs/<name>/rut --registry
   "$REGISTRY_ORIGIN" --tag "$GITHUB_REF_NAME"`.

`rut publish` reads the manifest's `name`/`version`, requires `--tag`
(if given) to be exactly `<name>@v<version>`, and requires a canonical
`http(s)` registry origin. The token comes only from `RUT_OIDC_TOKEN`
(never argv or logs). It first GETs the public exact metadata
`/api/v1/packages/<name>/versions/<version>`: a `200` exits successfully
without packing or uploading; a `404` packs that one package with the
existing deterministic packer and PUTs the bytes with
`Authorization: Bearer` and `Content-Type: application/zip`. It reports
`201` published, `200` unchanged, and renders every other server error
loudly (`409 version_exists`, `403 no_trusted_publisher`, …). The Worker
registry is the immutability authority. Gate: `cargo nextest run -p
rut-cli --test publish_lane` holds the exact-tag/version checks, the
existence short-circuit, auth header forwarding, and the one-packer
bytes.

History: the old repo-wide cut/publish scripts are deleted;
historical tags and their old assets remain history. Old committed
mirrors/envelopes are removed (the `myhost.zip` test fixture lives under
`crates/rut-lsp/tests/fixtures/`); the template scaffolds per-package
registry `version: "0.2.0"` rows + lock-v2 pins with the canonical
placeholder origin. The source zip is the ONLY package artifact (plus
manifest-declared provider artifacts inside it) — no tool loads compiled
guest bytes: there is no compiled wire, no `.rutbundle`, no `.rutc`, and
no symbol sidecar, so every program and every dep compiles from source
with the running toolchain.

Consumption law: a manifest may declare one canonical `registry` origin
and `deps` rows with a `version` descriptor (`x.y.z`/`x.y`/`x`/`latest`;
exactly one of `path`/`url`/`version`; `dev-deps` path-only). Lock
format version 2 pins registry rows as `{pkg, version, url, sha256}`
and direct url rows as `{pkg, url, sha256}`; any other `format_version`
refuses loudly and is never migrated or rewritten. Plain install resolves aliases via
public metadata, requires the canonical exact-version URL on the
declared origin and a version satisfying the request, verifies the
metadata digest against the downloaded bytes, then publishes; `--locked`
never requests metadata — it maps each registry row to a lock row
matching package + origin + satisfying exact version, fetches the
pinned URL only when cold, verifies the pin, refuses drift with
`rut.lock untouched`. `run`/`pack` are offline over the depot/lock;
packed source zips rewrite every dep to `path`, strip top-level
`registry`, keep package release `version`, and carry no registry
reachability. Gate: `cargo nextest run -p rut-cli --test
install_registry_lane` (local HTTP registry fixture; tampered digest/url
/alias refusals; locked no-metadata; run/pack offline).

## pkg-registry: web and worker are two artifacts with one seam (the one-seam law)

`pkg-registry/web/` is a self-contained React + Tailwind 4 npm workspace
(`web/package.json`, Vite + `@tailwindcss/vite`, one file per concern under
`web/src/{api,components,hooks,lib,pages}`, tests in `web/tests/`) that
builds to `web/dist/` — gitignored, never committed; `dev` and `deploy`
build it first. The worker (`pkg-registry/src/`) answers JSON or redirects
and emits no markup: the OAuth failures are `303` redirects to the web's
`/auth/error?code=<code>`. The seam is ONE config — `wrangler.jsonc`'s
`assets` block (`directory: ./web/dist`; `run_worker_first` names exactly
the worker's routes: `/api/*` plus every non-API route) — and ONE contract:
`pkg-registry/contract/index.ts` (types only; both sides `import type`;
the worker pins payloads with `satisfies`) plus the web's edge index
`web/src/api/endpoints.ts` (data only, no imports). The web's Vite dev
proxy derives from the same `run_worker_first`. Gates, from
`pkg-registry/`: `npm run typecheck`, `npm run lint`, `npm test` (the
worker suite in the Cloudflare pool + the web suite in happy-dom);
`tests/routes_gate.test.ts` names a routing or endpoint drift. The worker
suite never reads the web build, so `npm test` needs no `vite build`.

## VS Code extension — `npm run release` (build → gates → pack)

The extension (`integrations/vscode-extension/`) ships two local,
gitignored artifacts: `bin/rut-lsp.wasm` (the in-process LSP, built by
wasm-pack) and `rut-vscode-<version>.vsix`. One lane produces both, in
order:

    cd integrations/vscode-extension
    npm run release        # preflight (cargo+wasm-pack on PATH) →
                           # build:wasm (wasm-pack --target web) →
                           # grammar corpus + through-wasm e2e (+ the
                           # skip-tolerant host suite) → vsce package →
                           # byte-verify the wasm inside the vsix

- **Two crates — core + face**: `crates/rut-lsp` is the queries + actor
  core — the event loop, the session state, the envelope `wire` —
  native-clean AND wasm32-clean, and sealed to `Lsp` + `env::Io` (see
  the privacy wall above): ALL of its tests sit in `crates/rut-lsp/tests/`
  behind the public door — JSON envelopes in and out through `Lsp`,
  driven on the native `LocalPool` (`Lsp::spawn_native`) over an `Io`
  mock, sharing the `tests/common/` harness. There is NO unit-test
  tree (`src/tests/` is gone): an assertion the envelopes cannot
  express does not ship. The actor's scheduling and cancellation laws
  are pinned through the public ABI in `tests/sched.rs` using only `Lsp`
  methods and the fake `Io` — there is no `testing` facade and no
  private-machinery suite.
  `crates/rut-lsp-wasm` is the wasm-bindgen
  face: one exported `RutLsp` class whose every method delegates onto
  the core's `Lsp` handle; its deps are rut-lsp + the wasm trio
  (`wasm-bindgen`/`js-sys`/`wasm-bindgen-futures`) — the dep line is
  the law's proof. Add a feature to the core's queries and wire it
  into the face's `src/lib.rs` ABI methods; the old stdio face lives
  only in git history.
- **The read-only env law (dep lane)**: the extension injects a
  READ-ONLY fs capability (`src/env.ts` — sync `read`/`readDir`/
  `isDir`/`notify` over `node:fs`, plus the optional clock
  `wakeAfter` — plain `setTimeout`, the one machinery addition; no
  write, no delete, no fetch, and no business callback exists on the
  `HostEnv` contract in the crate's `js/index.d.ts` — toward the host
  the actor only ever ANSWERS, there is no event push) and the
  crate's event loop owns ALL dep logic — the walk and its scheduling
  live in the ACTOR (`reloadDeps` posts `Cmd::ReloadDeps`; the clock
  is an injected capability); the extension's whole dep lane is
  watchers + `void rut.reloadDeps(roots).then(() => re-schedule
  analysis of open docs)`. Url deps mount from the global store (`$RUT_HOME` — the
  crate never reads env — its store spelling is the relative `.rut/…`
  by law, and the adapter anchors it at the real home); a cold store is ONE
  hint per dep naming `rut install` (the rust-analyzer contract).
  The extension writes NOTHING, anywhere — a pure reader (the rename
  lane returns edits the EDITOR applies; no entry writes a file).
- **The three-lane ABI law**: `crates/rut-lsp-wasm`'s public surface
  is exactly three lanes — the provider queries (`analyze`, `hover`,
  `codeAction`, `complete`/`signature-help` with src,
  definition/inlay/references/prepareRename/rename, `legend`, `forget`),
  the workspace-scan push
  (`indexFile(uri, src, pkg?, file?)`/`parseManifest` — `indexModAt`
  is gone; the `file` argument is the module path the scan pushes, the
  path relative to the owning project's `src/` shell — the
  host's `findFiles` respects
  the editor's ignore rules the env cannot), and the dep pull
  (`setEnv` + `reloadDeps`, the deferred door the hosts ride;
  `resolveDeps` stays as the eager manual door — tests, cold boot,
  env-less hosts). No entry may bypass the env capability
  to mutate dep state: the old push family (`setLock`,
  `setDirectDeps`, `addDefNamed`, `addBundle`, `extractBundle`,
  `extractSrczip`, `docLen`, the stored-`complete` variant) is
  deleted; its behaviors live in the walk and its tests. The
  `complete`/`signature-help` entries take the source ALWAYS (the
  doc-sync law — a stored-only read races the analyze debounce;
  signature help fires the instant `(` is typed, so the stored doc
  may still be short the very paren that triggered the request).
  The rename write lane is the HOST's: the core answers
  `{edits, old_name, reject}` (never a name's newText), the extension
  verifies each target's current text and returns the one
  `WorkspaceEdit` — no entry writes.
- **The ABI face lives in the crate**: `crates/rut-lsp-wasm/js/index.js`
  (the envelope parsing) and `js/index.d.ts` (every LSP/wire shape) are
  assembled into the wasm package by `scripts/build-lsp-pkg.mjs` (run by
  every `build:wasm`), and both hosts — this extension and the demo
  playground — import `crates/rut-lsp-wasm/pkg/index.js`. A host must
  never declare LSP shapes; it may only map them (the extension maps to
  `vscode.*`). The contract has two gates: `npm run typecheck`
  (`tsc --noEmit`, now part of `npm test` and the release lane) and the
  `wire-shape` block in `test/e2e-wasm.js`, which asserts each
  envelope's exact key set through the shipped artifact — the only gate
  that can catch a Rust-side rename, since the wire is data.
- **When the frontend moves, the lane moves**: any change touching the
  lexer, parser, `rut-lsp-wasm`, or the TextMate grammar must run this lane
  (or at minimum `build:wasm` + `test:e2e`) before the work is done —
  a new syntax reads as false diagnostics through a stale wasm, and the
  corpus gate catches exactly that.
- **The gates gate the shipped bytes**: the e2e drives `bin/rut-lsp.wasm`,
  the pack embeds that same file, and the lane byte-compares the copy
  inside the vsix — a stale artifact cannot pass.
- **Style gate: biome, 4-space.** `npm run lint` (`biome check .`,
  config `biome.json`: space/4, width 100, single quotes; `syntaxes/`
  and `schemas/` excluded) fronts `npm test` and the release lane's
  gate list — keep it green with `npm run format`.
- **No version writes, no git**: the script packs whatever `package.json`
  says; a bump is a deliberate human act
  (`npm version X.Y.Z --no-git-tag-version`), and older
  `rut-vscode-*.vsix` files are listed, never deleted.
- `npm run release -- --dry-run` runs the build and the gates, then stops
  before packing.
- The demo carries its OWN wasm copy (`demo/public/rut-lsp.wasm`,
  `cd demo && npm run build:lsp`) — this lane does not refresh it.

## Docs: the book lives in `docs/`, RFCs are gone

- The user manual is an mdbook site: source in `docs/src/` (TOC:
  `docs/src/SUMMARY.md`), built with `mdbook build docs` (install:
  `cargo install mdbook --locked`). Sections: Quick Start, Tutorial,
  Core Concepts, Examples, Reference. The deployed book is
  <https://rut.hpp2334.com>.
- There is NO `rfc/` directory anymore — its content was distilled into
  the book. When code comments or older branches cite "RFC NNNN", map
  the topic to a `docs/src/reference/*.md` page instead of looking for
  the file. Do not reintroduce RFC-numbered citations in user-facing
  prose (docs, READMEs); historical mentions inside source comments may
  stay.
- Docs deploy: `node scripts/deploy.cjs --book` (pages project
  `rut-book` → `rut.hpp2334.com`); the demo target
  (`node scripts/deploy.cjs`) is unchanged.
- Book run buttons: qualifying ```rut blocks (those containing
  `offer function main`) get a "▶ Run" button (docs/theme/rut-book.js) that
  runs the block in-browser on the rut wasm engine. The artifact is
  the wasm-bindgen PAIR built from `crates/rut-wasm`
  (`wasm-pack build crates/rut-wasm --target no-modules --out-dir
  pkg-book --release`) and must land at `docs/wasm/` as `rut.wasm` +
  `rut-wasm.js` (the classic-script glue — the book page has no module
  loader); the heap mirrors the default (4 MiB), while
  the book host EXPLICITLY opts into 10M fuel — the mechanism default
  is OFF (engine `Limits::default()` is uncapped) and the
  playground's user-facing default is OFF too (opt-in via the fuel
  box; `DEFAULT_BUDGET.fuel = 0` is the ABI's uncapped encoding).
- `docs/wasm/` is gitignored build output (like `docs/book/`) — never
  commit the artifact; the `--book` deploy lane builds and copies it
  into the rendered book (mdbook 0.5 dropped
  `output.html.additional-resources`, so the lane does the copy).
- Tests run through `cargo nextest run` (cargo-nextest is installed),
  not `cargo test` — keep this for every test invocation. Run only
  tests directly related to the change when needed; never run the full
  workspace test suite. A test's scratch directory is a
  `rut_testkit::Scratch`; it dies with the test, and no test builds a
  temp path itself.
- Anti-rot gate for book code: `cargo nextest run -p rut-cli --test
  book_blocks` compiles + runs every runnable ```rut block in
  docs/src natively and must pass whenever book code blocks change.
  Blocks that cannot run yet are skipped in the test's SKIP table
  with the reason — clear entries there when fixing docs content.
- When you change language surface or CLI behavior, update the matching
  book pages in the same change — `mdbook build docs` fails on dead
  links and missing TOC files, so run it before committing doc edits.
- The book is English-only: `docs/src/` is the whole book. There is NO
  translation layer — no `po/`, no second edition, no language toggle,
  no gettext preprocessor. The gates before committing doc edits are
  `mdbook build docs` and
  `node scripts/deploy.cjs --book --dry-run` (the single-edition lane:
  en build + wasm + sanity gates, no upload).
