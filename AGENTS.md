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

## Planning: read the plan-rule skill before writing any plan

Any "plan X" / "design X" / design-convergence work — any document meant
to drive implementation later — starts by reading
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
Plans live in `~/.opencode/plan/<slug>.md` (the slug names the law); a
saved plan is a proposal — how, and whether, it executes is the user's
call.

## Frontend layering: one parse entry, lsp-wasm talks only to rut-lsp

**Call the layer whose abstraction you consume.** Document meaning
(classify, symbols, position math) → rut-lsp's
`doc` module. Syntax only (reprint, transform) → the grammar's
entry pair `rut_ast::parser::parse` / `parse_with_recover` (fmt does
exactly this), or `Doc::parse` directly. Nobody outside `rut-ast`'s
`parser` module drives `normalize → lex → parse` by hand — the
pipeline lives in the `Doc`.

- **One crate, three layers**: `rut-ast` is the lexer, the tree, AND
  its grammar — `src/lexer/` is the text/token base (source, tokens,
  spans, diagnostics, the splice), `src/ast/` is the vocabulary (the
  store, node structs, handles, the `AstPrinter`, the `Doc`),
  `src/parser/` is the grammar (the frame machine, the window entry,
  keyword tables). They co-change on every syntax edit, so they live
  together; the layers stay nameable so the layer law below can forbid
  reaching into the grammar from read-only lanes. The `ast` module is
  a sealed `mod` (the same privacy wall as rut-lsp's `doc`), so the
  tree vocabulary is reachable ONLY through the flat crate-root
  re-exports.
- **The AST artifact law (v6)**: `Ast` stores PURE STRUCTURE — the
  typed nodes, their spans/verdicts, the derived `TreeIndex`. NO src,
  no text, no tokens, NO interner (the session's name table rides the
  parse entry by `&mut` — the store keeps structure only; a tree name
  is `Name { ident, span }` and its text is `Doc::text(name.span)`).
  The artifact is the `Doc { src, toks, ast }` — ONE file: `src` is the
  file's own single-file `Source` (the lexer knows one file; the doc is
  one file), every span indexes its NORMALIZED text (never the caller's
  raw input), and `Doc::text(span)` is the join (text queries are
  span×src joins over the doc's own text; nothing else stores text).
  The leaf layer lives IN the doc: one deterministic linear pass
  (`rut_ast::lexer::lexer::lex_normalized`) per file derives it cold,
  the splice maintains it edited. A PACKAGE is the compiler's:
  `rut_compiler`'s `PkgFiles` — one `Doc` per module file, row `i`
  addressed as `ModuleId(i)`, row 0 the root module file
  (`index.rut`, key `""`), built only at load (`Doc::parse` once per
  row, in `session/files.rs`); cold — read doors only, no edit lane.
- **The filed-node law**: `rut-ast` knows one file — a `Span` is a bare
  range in one file's text and no type under `rut-ast` names a second
  file; the lexer, the grammar and `Doc` never lay files out — no base,
  no seam, no lift. The compiler walks one file at a time — the walk's
  own module (`Flow::in_module` carries it; no type holds an ambient
  current file); a handle, range or row kept past that walk is
  `InFile<T>` — the value UNDER its `ModuleId` (a position is
  `ModuleFileSpan = InFile<Span>` in `filed.rs`), read through ITS
  module's tree (`InFile::get(files)` / `.span(files)`); a declaration
  kept past its PACKAGE is `InPkg<T>` (`filed.rs` — the value under
  its `Spec` as well); a bare handle
  is a local of the walk in progress, filed under its module at its mint
  (`InFile::new(m, ..)`, `PkgScope::at` / `PkgScope::name_at`). The
  compiler's op table is `(pc, module_file, lo)`; a diagnostic is BORN
  with its module file key (`PkgFiles::diag`; the map keys the parse
  rows) and `label_diags` only spells it; lines are a module file's own
  (`PkgFiles::line_of` / `line_start_of`) — a stack frame in a child
  file reports that file's line. `ModuleFileSpan::NONE` is the one
  "no position".
- **The capsule law (v4)**: nodes are POD; mutation is MODELED — parse
  constructs, `Doc::edit` repairs; no field pokes anywhere. `Ast`'s
  mut doors (`new`/`alloc`/`set_root`/`set_errors` + the edit
  lane's repair doors `reseal_root`/`remove_any`/`index_invalidate`)
  are `pub(crate)` — the parse/edit lane is INSIDE the crate, so the
  compiler enforces the capsule: outside crates can only read
  (`root`/`errors`/`is_clean` and the geometry
  doors), even holding an owned `Ast`. Handles are stable for the
  tree's lifetime (slot-map arenas; removal punches holes — a stale
  handle dies loudly on read, never reads yesterday's node). Behavior
  lives on nodes and handles with the store as ctx (`h.get(ast)`,
  `root().items(ast)`, `slot.span(ast)`) — no smart objects, no
  per-node back-pointers, no builder ceremony. The same law governs
  the computed artifacts — `Doc` and `Document` (read doors only;
  consumers hold the doc and borrow) carry private fields. The
  interner is one-way: its only doors are the forward
  `intern`/`lookup`; nothing reads a name's spelling back out of an id. Plain
  records (node structs, index rows, driver/lir rows, rut-lsp's
  wire-bound `Analysis`) stay open — many construction sites, no
  invariant.
- **One grammar engine**: the one entry is `parse_item_window`
  (pub(crate)) — a token window in, root-level items out; a cold parse
  is just the window that covers everything. `Doc::parse` rides it,
  the edit lane rides it with the dirty tail into FRESH slots of the
  live store, and a package's load rides it once per module file over
  that file's own tokens — no second parser to drift. One window is one
  file's tokens over that file's OWN line table; the entry is told
  NOTHING about files. The file is the parse unit (recovery, the BOM
  skip, and the once-per-parse nesting verdicts end at the file
  boundary), and no window reads across a file boundary.
- **One mutator**: `Doc::edit(Edit)` is the only way a document
  changes. Inside (all private): `src.edit` → the token splice
  (`splice_tokens` → `TokenChange`) → the lex-fence prefix rebuilt →
  the dirty reuse unit found (v1 granularity: the ROOT ITEM; recovery
  backtracks past fences) → dropped subtrees punched into holes → the
  window reparse into fresh slots → splice under the surviving parent
  → the tree index INVALIDATED (the next read rebuilds it with the
  same deterministic walk a cold parse runs — the plan's in-place
  patch is consciously superseded; a finer reuse-unit granularity is a
  later knob). The wire shell adapts protocol → `Edit`
  (`Document::sync` = `Edit::between` + `doc.edit` + the lazy views
  dropped) — never diffs below the adapter. Edit ≡ cold is
  property-tested per stage: token splice ≡ cold lex
  (`crates/rut-ast/tests/splice_props.rs`), edited doc ≡ cold parse
  (`crates/rut-ast/tests/doc_edit_props.rs`) — the tests' seeds derive
  from each file's bytes, never its path, so every checkout runs the
  same fixed sequences (doc K = 16, splice K = 64), and a found
  counterexample becomes a literal pin.
- **Doors are questions**: no raw `src()`/`toks()`/`line_starts()`
  handouts on `Doc` — text is `text(span)`, lines are
  `line_of`/`line_span`, tokens are `tokens_in(span)`, `name_at(pos)`
  the fence residue, `bindings()` the locals pass. The tree geometry
  lives on `Ast` (`node_at`/`parent`/`span_of`/`ancestors`/
  `is_incomplete` over `AnyHandle`); position questions walk the
  generic machinery (`node_at` → `ancestors` → `downcast`) — there is
  no `context_at` and no position-verdict enum: a feature is asked of
  a `(World, FileId)` pair — context, never a verdict. The editor's
  one classification of a caret is rut-lsp
  `resolve::Cursor` — a consumer of that geometry, not a second one.
- **Scoped token lane**: `name_at` is the fence residue, `tokens_in`
  the classifier's window — no other token interpretation crosses
  rut-ast. Outside the classifier (rut-lsp's `doc/tokens.rs` +
  `legend.rs`), no lsp code matches `Tok::`.
- **The span law (v3.1)**: a decl's span starts at its FIRST source
  token — modifiers included — and ends at its own terminator (`}` /
  `;`); a block's and a when-arm's span end at their own last token,
  and a block that never received its `{` spans nothing. The
  brace-bodied type decls (struct/interface/enum and
  the `primitive` family) also record `body_span` (the `{..}`
  region, braces included) — the head slice's right cut.
- **The modifier-node law**: modifiers are spanned child nodes
  (`ModifierNode`/`ModKind`) riding the decl in source order; the old
  flag fields are gone — flags are DERIVED accessors on the node
  structs (`vis()`/`is_async()`/`is_static()`/`marker()`/`linkage()`/
  `ambient()`), single truth in the tree. Views derive `ambient`/vis
  the same way — nothing stored, nothing stale.
- **The one-record law**: `struct` is the only user-defined record
  declaration — `class` is an ordinary identifier, not a keyword, not
  a declaration, not a node. Field visibility is the seal on the
  literal: `C { .. }` is legal at a site iff every field of `C` is
  visible there (the one home is `PkgScope::field_vis_err`), and the
  every-field-covered law still applies once it is legal.
  No struct has a call form: construction is a struct method
  (`C::new(..)`) or a record literal where every field is visible —
  `[constructor]` and `[iterable]` are retired (v31), `[disposal]` is
  the one marker.
- **The node law** — a module is a FILE, keyed by its record's stem
  (`ModuleEdges::key_of`; `index.rut` → `""`, `a/b.rut` → `"a/b"`,
  `a/b/index.rut` → `"a/b"`), one row of its package's `ModuleTree`
  (the one-module law); ancestry is pointer-following, and the key is
  the module's whole name — nothing declares a module in source.
- **The LSP verbatim law**: decl text in hover/completion is a
  `Doc::text(span)` slice on the OWNING document; only source-less
  text (inferred or absent — e.g. inlay hints) is rendered.
  fmt reprints literals as span×src slices too (radix / underscores /
  escapes / hash levels survive) — the fmt lane re-derives nothing
  but parens and layout.
- **The parse entry law**: recovery is NOT a knob — the ENTRY is the
  choice, and both take the source BY VALUE (it moves into the
  artifact) and the session's name table BY `&mut` (the parse interns
  into it; the store keeps no interner). `parse(src, names) ->
  Result<Doc, Diag>` is fail-fast
  (`Err` = the first diag; `Ok` implies `is_clean()`);
  `parse_with_recover(src, names) -> Doc` is ALWAYS a tree — both are
  thin wrappers over `Doc::parse`. There is no opts row: docs ALWAYS
  graft (the enriched `graft_table` rows ride every parse; the grammar
  never consults comments). Production lanes ride the recovering entry
  and pair it with `ast.is_clean()` / `ast.errors()`. The recovery
  ladder: part damage → `Error` slots beside the survivors (every slot
  enum carries `Error(Handle<ErrorNode>)`); identity damage → fences
  (an `ErrorNode` covering the unparseable region, in the list it
  belongs to); lex rows → root-level pre-seeded fences (the doc's
  managed prefix, rebuilt wholesale by the edit lane). `ast.errors()`
  is the flat ordered view of every diag (the panel); the
  positional view is the `ErrorNode`s in the streams.
- **`rut-lsp`'s `doc` module is the only grammar lane**, and its
  parse lane is `Document::parse` (one mode, editor opts baked —
  recovering always). The module is
  SEALED (`mod doc;` — a private decl hides even its own `pub`
  items), so the queries spell `crate::doc::…` and no consumer
  reaches past the ABI; `rut-ast` stays as shared tree vocabulary,
  `rut-driver`/`rut-ir` are other lanes. The grammar tests drive the
  parser via rut-ast's own test suite (the sanctioned seam, like
  the futures LocalPool); the fail-fast `parse` door exists for "a
  diag means stop" callers — today only rut-ast's own tests — while
  fmt/doc/driver ride the recovering entry. The LSP side pins the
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
  rendered once at mint from its structure. One session owns one table.
  The source gate `crates/rut-compiler/tests/one_way_gate.rs` refuses
  the reverse doors (`interner.name(`, `.names()`, `sym::text(`) and the
  spelled-structure shapes (`.split_once('<')`, `.starts_with('#')`, …).
- **The one-world law**: every file in the session's world — the
  open doc, builtin's tree, the walked deps, the
  workspace pushes — is
  one `File { doc, stamp, open, decls }` in one `World`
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
  root-relative record) and `ModuleEdges::resolve` (the resolver). An LSP
  copy of any of them is forbidden: the adapters in `resolve::mods`
  carry the world's stamped files INTO the pure walks; they never
  re-spell a law beside it.
- **The compiler class face**: `rut-compiler`'s modules are all
  private; its one public face at crate root is the capability classes
  (`Compiler`, `ModuleTree`, `ModuleTreeBuilder`, `ModuleEdges`)
  plus the data and result records they speak. Inside private modules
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
- **The scope-types-build law** (Law 2): the WALK owns the type rows
  and the program's code — `Types` (identity, layout, instantiations;
  they grow while bodies compile) and `ProgramBuild` (`pkg/sink.rs`,
  one per program compile) are created once by `GraphWalk::run`, lent
  to every package compile and every emission, and moved onto the
  `Program` at the end; a package compile owns the name world
  (`PkgScope` — the package's names: levels 1–4 of one scope chain,
  asked from a module, complete after `declare`) and the fields of its
  `Build` (what the compile alone owns: its diagnostics, its queue, its
  cycle guard, the generic check's scratch rows); `Build` is the handle
  a compile holds over the program's code (`Build::over`,
  `Build::scratch`); private fields, every question and write a door. A
  stage is a function whose signature names exactly the borrows it needs
  (`&Pkg`, `&PkgScope`, `&mut PkgScope`, `&Types`, `&mut Types`,
  `&Build`, `&mut Build`, or a consuming move) — no compiler object to
  take `&mut self` on; a stage's working state is a local, and if a
  later stage needs it the stage answers a named record. The file is a
  parameter of a question: a resolver door takes the module it resolves
  in; the only current file is a walk's own (`Flow`'s), and it never
  outlives the walk. The snapshot seam is a function boundary
  (`exports::mint_rows` writes; `exports::snapshot` reads). A stage's
  answer owns what it carries, and is one list of one record; a fact
  another field already states is not stored. The chain is one
  structure: `FnScope` — the body's locals, level 0 — then
  `PkgScope::lookup(in, id)`, levels 1–4, precedence the order of the
  levels; a body never binds (`FnCompiler` holds `&PkgScope`; an import
  edge is a root item, so level 1 is complete before the first body). A scope
  maps names to declarations; the types map structure to identity; a
  field keyed by a name lives in `PkgScope` (`alias_targets`,
  `foreign_inherents` — `alias_targets` behind a `RefCell`: interior
  mutability in the name world, where the law says a body reads the
  scope by shared borrow; it awaits a ruling), one keyed by a type or
  structure lives in `Types`. On `Types` a door is named for its job
  (read `table()`/`name`; find `find_inst`/`find_iface`; instantiate;
  place; resolve; record/ask; predicate `is_err`/`mentions`) — the
  receiver already says *type*, so a door there does not: no `mk_*`, no
  `add_*`, no `ty_is_*`, no `ensure_*`; a door that needs a name's
  meaning takes the scope as a parameter. The one-word clause is **the
  one-spelling law** below.
- **The one-module law** (Law 3): in the compiler a module is one row:
  `ModuleId(i)` is node `i` of `Pkg.modules` and row `i` of `Pkg.files`,
  whose items are `files.items(ModuleId(i))`; `ModuleFileId` and the doc
  bridge do not exist; `InFile<T>` files its value under a `ModuleId`.
  The package's module tree is `ModuleTree`, spelled `Pkg.modules`; its
  files are `PkgFiles`, spelled `Pkg.files`. The compiler's loads are
  file-complete: `Pkg::load` is the one constructor and asserts it (a
  staged package whose child rows skip a parent is not a package). A
  package is its module files — one list: `StagedPkg.files:
  Vec<ModuleSource>`, `ModuleSource { text, file }` with `file` the
  RECORD root-relative under `src/`; root `files[0]` (record
  `index.rut`, spelled once by `ModuleSource::root`); the load orders
  the list (stable sort by `key_of(file)`) and asserts the first row is
  the root. Provenance says what happened: `declared_by: Option<Spec>`
  lives on `StagedPkg` and on the table's row
  `LoadedPkg { pkg, declared_by }`, never a field of `Pkg`; the dep door
  answers heads (`PackageTable::resolve_dep`). The word `mount` stays
  retired in the compiler (`word_gate` holds it); the loader resolves
  module edges — `ModuleEdges::resolve_graph` is the pure reachability
  walk (the editor's dep walk rides it), `ModuleEdges::stage_children`
  the compile's recording door, `ModuleEdges::key_of` the one record →
  key law. The editor lays its own trees from the world's stamps
  (`ModuleTreeBuilder::add_row`/`set_reexports`; `PkgTree::file_of`).
- **The file-is-the-module law**: a module IS a file — a package's
  module set is exactly what its own-package import edges reach from
  `src/index.rut`, staged by `ModuleEdges::stage_children`; nothing in
  source declares a module (there is no `mod` item), and a file no edge
  reaches is not in the package. An import cycle between files is
  refused (G7); a re-export cycle stays G5.
- **The specifier law**: `spec_kind` in rut-ast is the one spelling
  check — `@`/`@/a` names from `src/` (own-package), `./`/`../` from
  the importing file's directory (own-package), a bare name a
  dependency's barrel (`PackageTable::resolve_dep` answers it). An own
  stem probes `{stem}.rut` then `{stem}/index.rut`
  (`ModuleEdges::probes`); both present is the loud ambiguity.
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
- **The generic law** (Law 4): the owner compiles once — a package is
  compiled exactly once, nothing is replayed or seeded into it, and its
  program is never replaced. A generic body is checked once, in its
  owner, against its `#<param>` placeholder rows; the check records the
  package's diagnostics in `Build.diags` and emits nothing (no window,
  no rows, no stubs — a body is not refused for a template-emission
  limit because nothing is emitted from the check). An instantiation is
  emitted beside its owner, where it is met: the moment a consumer's
  body meets one, the compile asks the graph (`emit` / `instantiate`)
  and the body compiles once in the owner's name world over the
  program's `Types` and `ProgramBuild` — the ask borrows them; one row
  is named by every consumer and the body, each reading the one table
  where the owner wrote it. The owner's name world is kept parked for
  the emission (`PkgScope`, the export view parked on the node). Two
  compiles are alive at once, so the name table is a
  parameter of the doors that intern (`&mut Interner`), never a field of
  `Types`. A cycle is refused by name — the emission stack holds the
  declaration whose ask is open, and the ask names the declaration that
  closes it. The words are `Instantiation`, `emit`/`instantiate`;
  *seed*, *request* and *carried* die.
- **The final-id law** (Law 5): the program's tables are ONE set, owned
  by the program compile; a package compile borrows them. Every id — a
  type row, an interface descriptor, a function slot, a const — is the
  program's id, final at its mint, and nothing renumbers, places, claims or
  unifies it afterwards. One row per structure: `TypeTable::intern`
  over the one table (`a == b` is the only test of same type); one body
  per instantiation: `ProgramBuild.bodies`, keyed `InstKey { decl,
  args, origins }` — the first asker mints, a later asker is answered
  the first's. A `TypeId` is the row's index; nothing is allocated,
  carried, budgeted or merged. A consumer reads a dependency's rows
  where they are; nothing crosses, and the export view names final ids.
  `finish` is the walk's last act: the declared-fill check and
  `Program::unsettled_id()` run immediately before it. A key names its
  declaration — `(Spec, ModId, node)`, spelled `InPkg<T>`; no key
  carries a spelling after the name is resolved, and where the thing
  keyed is not a declaration the key is what IS unique program-wide (a
  trait instantiation by its base descriptor's id, a host thunk by its
  registration string). A parameter is its generic's row, asked of its
  declaration, never a name scan; no checker door compares two rows'
  structure.
- **The describe-then-intern law** (Law 6): a shape is described before
  it exists — `TypeComposing` is a type described out of ids already in
  hand (a leaf `TypeId`; a node one of `Array`, `Opt`, `Map`, `Tuple`,
  `Fn`, `IfaceObj`, constructed by `array`, `opt`, `map`, `tuple`,
  `fn_`, `iface_obj`; private kinds; it nests as a tree). One door makes
  it exist: `TypeComposing::intern(self, types, names) -> TypeId` —
  leaves first, left to right, reuse-or-create (`TypeTable::intern`) at
  each node; the six makers' work (family tag, label rendered once from
  the parts' labels, the `?T` boot row, a tuple's field names) lives
  here and nowhere else under `crates/rut-compiler`. A call site writes
  the type, not the steps to it — no caller holds an id it only meant to
  wrap; `shape_at` is the free `shape` translation and `shape_ty` one
  `intern`; the annotation resolvers describe the node they are at and
  intern it. Leaves are ids; resolving a name to the first id stays in
  `resolve`/`instantiate`; per-site rows (capture cells) compose
  privately and keep `push`.
- **The collected-program law** (Law 7):
  `ProgramGraph::collect(table, roots)` is the only reader of import
  specifiers and the only asker of `PackageTable::resolve_dep`. It is
  depth-first from each root; a
  node is a package — the loaded `Pkg`, its import sites, the nodes it
  binds — and the nodes
  stand in topological order (everything a node uses precedes it; an edge
  is `Head::Dep(i)` with `i` earlier). A site's head has three verdicts:
  `Dep(i)`, `Own(m)`, `Unresolved(diag)`; a bad head
  is the diagnostic made at the site and the site binds nothing; a cycle
  is the `Unresolved` at the site; collection goes on. Bare specifiers
  resolve to deps; `@`/`./`/`../` specifiers resolve against the
  package's own rows via `ModuleEdges::resolve`. Every later pass
  reads that structure and nothing re-reads a specifier: the gate walks the
  nodes in order (each one's parse panel, then its bad heads); the
  compile pass walks them in order (a node's `BoundDep`s are one per
  entry of its `deps`; its `ImportLeaf`s are read off its sites).
  `GraphWalk` holds the graph as its one state (`graph`, `diags`); a
  node is `Collected` or `Compiled` (the parked name world, the export
  view it laid), never replaced; the answer is the `Program` — the
  walk's `finish` lays it from the nodes in order and finishes it.
  `check_program` is `collect` over every loaded package and the gate's
  head half. A package with an unclean parse panel never enters a compile
  — the graph gates every package in the program's package set before any
  lane reads a tree for meaning.
- **The stage-capsule law**: state lives with the stage that touches
  it. A stage is its own TYPE with private fields — the graph walk
  (`graph::walk::GraphWalk`: `graph`, `diags`), the
  collected graph (`graph::program::ProgramGraph`), the emitter
  (`graph::emit::Emitter`), the import index (`graph::imports::ImportIndex`), the
  package name world (`pkg::scope::PkgScope`), the type rows
  (`pkg::state::Types`), the type shaper
  (`pkg::state::composing::TypeComposing`), the emit sink
  (`pkg::build::Build`), the program's code
  (`pkg::sink::ProgramBuild`), and the body compiler's capsules
  (`FnScope` in `pkg/body/fn_scope.rs`, `Code`, `Captures`, `TyEnv`,
  `Splice`, `Flow`); a capsule's initial state has one home,
  its constructor (`GraphWalk::run`, `ProgramGraph::collect`,
  `Emitter::new`, `PkgScope::new`, `Types::new`, `Build::over`,
  `ProgramBuild::new`, `FnScope::new`) — no outside
  struct literal, no
  input written after construction; a loop's own state is a local; maps
  written in lockstep are one map of one record; a stage boundary passes
  a named record (`CompileInputs`, `BoundDep`, `MintedExports`,
  `GraphOutput`, `ProgramOutput`), and a borrowed resource is a borrow, never an owned
  field taken and handed back; nothing is write-only or constant and
  nothing carries `#[allow(dead_code)]`; a door's name says what it does
  in plain words (`bind::deps`, `declare::all`, `generic_check::check` —
  never `ensure_*`). Plain input/output records stay open.
  The body compiler is the same law as a composite: `FnCompiler` holds
  `&PkgScope`, `&mut Types`, `&mut Build`, `&mut Interner`, `&mut
  Emitter` and the fingerprint capsules, each sealed in its own leaf file
  (`fn_scope` / `code` / `captures` / `env` / `splice` /
  `flow`); a sibling reaches state through a door, never a field, and
  `capsule_gate.rs` pins the capsule list and `FnCompiler`'s field list.
  The gate `crates/rut-compiler/tests/capsule_gate.rs` names a drift.
- **The body-home law**: under `pkg/body/` every concern has one home. A
  file is one concern and is named for it; a `mod.rs` is a surface; a
  dispatcher holds only its dispatch (each lane is a function in the file of
  its concern); no function exceeds 300 lines and no file 800; a concern's
  state is a capsule sealed in its own leaf file.
  `crates/rut-compiler/tests/body_home_gate.rs` names a drift.
- **The parked-stack law:** an async body is an ordinary function and
  `await` (`Op::Await`) parks the running task's call stack — a task
  owns its stack (`engine/task.rs`), the machine has one active stack
  (a drive step swaps a task's stack in and the previous one out,
  `engine/future.rs`), cancellation is an unwind of a parked stack (its
  frames release top-down, `[disposal]` bodies run in the drain, the
  future settles `Cancelled` and its waiters cancel with it); a future
  is one engine cell (`CellData::Future`) with one driver and any
  number of waiters. A new long-lived register needs nothing — a
  park copies no register anywhere. The
  `an_abort_after_a_park_*` / `a_fuel_park_inside_a_task_*` tests of
  `crates/rut-vm/tests/future/` name a drift.
- **The stub-signature law**: a bodiless member's signature resolves
  under its instantiation's substitution — the env a stub hands the
  resolver is `inst.subst`, the same env a body hands it
  (`pkg/body/compile.rs`; the body's door is `FnCompiler`'s
  `resolve_sig_ty(node, &self.subst, ..)`), never an empty env. A
  well-formed intrinsic stub records no diagnostic and mints no row.
  The gate `crates/rut-compiler/tests/intrinsic_stub_sigs.rs` names a
  drift.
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
  grants engine privilege (`intrinsic`, `__builtin_*`, gated-origin
  rows, rows under the `builtin::` registration scope); the reserved
  NAME is verified only where bytes are visible — the driver's compose
  door adopts or refuses. A gated export row names its capability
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
  loaded. `Compiler::load` consumes each staged `StagedPkg` into a
  crate-private `Pkg` whose `files` IS the package — every file moved in
  as its own `Doc` (`Doc::parse` at load, in `session/files.rs`, keyed by
  its `ModuleId`, row 0 the root `src/index.rut`; `Pkg::load` sorts rows
  by `key_of(file)` and asserts row 0 is the root), the module tree laid from the same rows
  — and every lane (the program check, the walk, the script, the host
  rows) READS that map. Each file's own item list is the declaration
  index: nothing copies it and nothing is built from it (`PkgFiles::items`
  is the one door; the tree-is-the-index law). The package's error panel
  is its files' panels in file order. The session owns ONE name table
  (`Compiler` is the package table plus the name table); the doors that
  intern take it as a parameter — two compiles intern at once. File
  geometry lives in each module file's own `Doc` — `ModuleTree` keeps
  only the record laws. A package key is `rut_compiler::Spec` — a
  package's name and the fingerprint of its files (`rut.jsonc` +
  `src/**`), computed by the driver at every load lane, carried typed
  through the session, the graph and the checker; a name resolves to a
  package when exactly one content claims it; the IR's owner fields stay
  text (the key's spelling). No lane joins, copies, or re-parses a
  file's text: in `rut-compiler/src` the only parse entries are the load
  (`Doc::parse` is the load's parse entry, one per module file, in
  `session/files.rs`) and the loader's pre-session edge discovery
  (`mods/edges.rs`); the gate
  `crates/rut-compiler/tests/parse_once_gate.rs` names a drift. A
  package with an unclean parse panel never enters a compile — the graph
  gates every package in the program's package set before any lane reads
  a tree for meaning. Diagnostics render off the session the same way —
  a diag is born keyed (`PkgFiles::diag`; the map keys the parse rows)
  and `diag_file` spells its file string with the package's LABEL — its
  name while unique in the session, its package key otherwise
  (`Compiler::label`) — as `label` for a root file, `label/<key>`
  for a child (the record's stem) — no rebase; and `Compiler::render_diags` /
  `Compiled::render_diags` borrow the loaded texts, so no caller keeps a
  source map to label a diag. The compose door moves what it loads
  (`Session::builder().bundle(bundle)` takes the program by value —
  `Bundle::into_walk`), and `Compiled` carries the session: a run is
  composed, never assembled.
- **The package-pipeline law**: a package's compile is ONE ordered
  list of named stages — `pipeline::compile`/`run` (`pkg/pipeline.rs`)
  is the only place the order lives; no stage calls another, and there
  is no `PkgCompiler`. A stage reads only what earlier stages handed it
  as a named record (`CompileInputs`, `HostRows`, `Bound`, `MintedExports`,
  `ModuleExports`) and answers what later stages
  read; its working state dies with it. The compile borrows the walk's
  one table and one sink and owns its own slice of the compile: the
  name world (`PkgScope`) and the emit handle (`Build`, `pkg/build.rs`
  — the fields ONE compile owns; the program's code is the walk's
  `ProgramBuild`, `pkg/sink.rs`) live
  only inside the schedule; every stage is a free function in its file
  taking the borrows it needs (`host::lay`, `bind::deps`,
  `bind::must_bind`, `declare::all`, `bodies::run`, `mono::drain`,
  `mono::build_vtables`, `mono::disposal_impls`, `exports::mint_rows`,
  `exports::snapshot`, `roots::published`/`roots::private`,
  `generic_check::enumerate_closed_unions`, `generic_check::check`,
  `exports::finish`).
  The graph compiles many packages through three passes — `collect`,
  `gate`, `compile` — and answers the `Program` (the collected-program law).
  The list has one seam that is law: `exports::mint_rows` is the
  export view's write half — the rows above the seam name the ids other
  packages bind, and an id cannot go stale (it is final at its mint;
  nothing renumbers it), every stage below it mints only what this
  compile alone knows; `exports::snapshot` is the read half. Bodies
  compile in two
  bands — published (before the seam) and private (after it) — each
  band one call answering its `Inst` list in fid order, never sorted;
  the exported generic bodies are checked once beside them
  (`generic_check::check`), and the instantiated bodies are emitted
  beside their owner (the ask compiles once in the owner's name world).
  The package's diagnostics are ONE list
  (`build.diags`): a stage answers `TcResult`, the list stops the
  pipeline, and a program leaves only with the list empty. No function
  in the pipeline's stage files exceeds 300 lines. The gate
  `crates/rut-compiler/tests/pkg_pipeline_gate.rs` names a drift.
- **The stage-tree law**: the source tree IS the pipeline. A directory
  is one stage or one state owner, named for what it does today — never
  for a retired phase; `mod.rs` is a surface (module decls, re-exports,
  the primary type); a record or a message lives with the stage that
  produces it and its consumers import it. One package's compile is one
  tree, `pkg/`: `pipeline` is the schedule; `bind`, `bodies`, `roots`,
  `exports`, `generic_check` the stages; `build` the emit sink; `sink`
  the program's code (`ProgramBuild`); `mono` the instantiation-queue
  driver and the dispatch tables;
  `declare/` and `resolve/` the declaration and resolution stages;
  `state/` the checker's type tables, one owner per file
  (`composing.rs` is the shape door); `body/` the per-function compiler
  (its files, functions and capsules are the body-home law's;
  `body_home_gate.rs` owns its inventory). The graph is `graph/` — the
  collected `program.rs`, `imports.rs` (the import index), `inputs.rs`,
  `emit.rs`, `walk.rs`; `session/` loads the packages, `dump.rs`
  renders the program's IR pane. Nothing under `state/` imports a
  stage module or names a stage function — the body compiler lives in
  `body/`, the queue driver in `mono.rs`, and the queue is reached
  through doors, never a field: a move changes no field's visibility (a
  private field's users stay descendants of the module that defines the
  struct). The gate `crates/rut-compiler/tests/stage_tree_gate.rs` names
  a drift.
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

## rut-vm rings: heap ← engine ← host

`crates/rut-vm` is three rings behind two public faces (`heap` — the
value vocabulary, `interp` — the machine API); the heap face is the
ring-0 vocabulary, the other two rings are private:

- `heap/` (ring 0) owns bytes and death: `Slot`, `Trap`, cells, the
  arena, blocks, the keyed table, the opaque store, the `Heap`
  manager. It never names `Program`, `Vm`, or a host type.
- `engine/` (ring 1) is the machine: `Vm`, frames, op bodies,
  natives, the scheduler's tasks (`engine/task.rs`) and the future
  lane (`engine/future.rs`) — the async driving loop — disposal,
  traces, and the raw `RootRet`. It speaks `Slot` only — never `Value`, `Ret`,
  `HostRegistry`, `HostPkg`, `Completer`, or `Opaque<T>`.
- `host/` (ring 2) is the embedder ABI: `Value`, the typed boundary,
  the registry/pkg/completer, the engine-owned rows, the boot join,
  and the builder.

Dependencies point one way: `heap` ← `engine` ← `host`.
`interp.rs` is the machine face (`pub use` only, never a ring).
`engine`/`host` are private modules; `heap` exposes only the value
vocabulary.

**The finished-program law:** the `Program` is the executable
artifact and the compiler is trusted to produce it well-formed — the
machine boots it as-is, with no `Image` and no boot-time re-check
(the source-only law removed the wire a re-check would guard; a
miscompile is out-of-bounds access in a native host or a wasm trap,
by decision). The machine's tables are fields of `rut_ir::Program`:
`disposal_impls` is born where its impl is minted; `type_repr`,
`ref_regs`, `data_ref_fields` and
`op_tags` are filled by `Program::finish()`, whose one production
caller is the walk's `Emitter::finish`. The VM reads them through `Code`
and derives nothing at boot. The one op table (`op_table!`, the
`T_*` tags, `tag_of`, `NTAGS`) lives in `rut-ir`; the compiler and
`rut-vm-threaded` both expand it. A hand-built `Program` (a fixture)
calls `finish()` itself before `Vm::builder().program(rc)`.

**The public-face law:** a `pub` item on the machine exists for an
embedder path (the tables in `docs/src/reference/embedding.md`); a test
never gets a `pub` door on `Vm`/`Heap`, and there is no test-only facade
or feature. A test asserts the protocol's answers (`pending_tasks`,
`Idle`) or the fixture's own slots — never a queue or poll-set receipt.

**The block law:** every variable-size payload — `str` octets,
`bytes`/`[T]` element runs — lives in a refcounted block; a cell holds
a window `Blk { block, off, len, cap }` on it. A slice shares the
block (O(1)); a write needs sole ownership — `reserve_append` copies a
shared block before the first append. There is no view kind: a slice
of a `str` is an ordinary `str` cell, and a block carries its own
charge (a cell charges its header). For arrays the write gates are
`Heap::arr_unshare` (`set`, `pop`) and `Heap::array_reserve` (`push`);
a slice of a `[T]` is an ordinary `[T]`. A new array-block write goes
through the gates, never around them.

Within a ring, one file is one concern and `mod.rs` is a surface
(module decls + re-exports + the ring's primary type) — never a
catch-all. Tests live in `crates/rut-vm/tests/` as integration crates —
`src/` carries no test code (the test-home law, gated by
`rut-testkit/tests/test_home_gate.rs`).

## Packages: `pkgs/<name>/rut` — the rows-earn-the-crate law

`pkgs/` is the repo's ONE user-package home. A package is one directory
named by the package (`ink` → `pkgs/ink/`) whose `rut/` is an ordinary
package directory; the row carries a `host/` crate iff its rut source
declares `host function` rows — the crate exists to carry their bodies,
and nothing else earns one. `ink` and `http` carry rows and their crates
(`rut-ink`, `rut-http`); `flow`, `json` and `sse` are pure rut — `rut/`
alone, no crate, no door.

- **The layout**: the directory IS named by the package. `rut/` is an
  ordinary package directory — `rut.jsonc` naming itself (`"name"` = the
  directory) with `"version"` equal to the root `Cargo.toml`'s
  `[workspace.package] version` (version lockstep — one bump, every
  row), plus `src/`. `pkgs/<name>/rut` is the ONE address of a row's
  source, whatever `rut pack`/`rut publish` name, crate or no crate;
  inter-package `path` rows point into the sibling's rut half, two levels
  up from the manifest's own directory (`"../../http/rut"`). `host/`
  (beside host rows only) is the crate `rut-<name>` (lib `rut_<name>`).
- **The engine-surface home law**: `builtin` is NOT a `pkgs/` row. Its
  source tree lives beside its carrier crate at
  `crates/rut-driver/builtin/` in package-directory shape (`rut.jsonc` +
  `src/`), embedded by `crates/rut-driver/src/builtin.rs`
  (`BUILTIN_FILES`), mirrored by the CLI and LSP through `BUILTIN_FILES`,
  and seeded by the VM. It has no crate, is never offered, published, or
  depended on, and no production file reaches it by a `pkgs/` path. A
  test-only package is a fixture under `crates/<crate>/tests/data/<name>/`.
- **The artifact is the zip**: `rut pack pkgs/<name>/rut` answers the
  source zip — what `rut publish` uploads and what every embedded
  package zip is made of. The ONE packer is `rut_native::pack_dir`; its
  build-time door is `rut_native::embed_zip(dir, name)` (a build script
  writes `$OUT_DIR/<name>.zip`, `rerun-if-changed` armed on the
  directory). A package crate's `build.rs` is exactly
  `embed_zip(Path::new("../rut"), "pkg")` behind `pub const ZIP`. There
  is no hand-kept embed list and no second packer.
- **The door answers both halves** (a row with host rows): the crate's
  whole surface is `pub const ZIP` + `pkg()` (plus `http`'s transport
  variants), each answering a `rut_driver::Package`.
  `Session::builder().package(p)` is a library mount + the body install
  (first-mount-wins; the program's own bundles outrank it). The halves
  stay separately reachable — a host that must not mount sources (the
  CLI) installs `pkg.hosts` through `.host(..)`; a host that compiles
  without a chain (the playground) reads `ZIP`.
- **A pure-rut package is mounted as SOURCE, never offered as a
  crate**: a program's manifest names it (`path`/`url`/registry row)
  and the walk mounts it; an embedder does the same through its
  manifest; a host that compiles a fixed offer with no filesystem (the
  playground `rut-wasm`, the bench probe, the rgh suite's hand world)
  embeds the rows it offers in ITS OWN `build.rs` through
  `rut_native::embed_zip` and reads them back with `include_bytes!`. A
  test takes a repo package's zip through `rut_testkit::package_zip(name)`
  — the same packer's bytes (a crate's `ZIP` is byte-identical:
  `packages_gate` pins it).
- **No path reaches; no second home**: no production `src/` line finds
  a package by a tree path, and no crate but the package's own hosts its
  bodies (`rut-std`, the tree lane, `std_pkg!` are gone — the words
  name nothing). The tree-path reach lives in BUILD scripts only,
  through `embed_zip`. A test may READ a package file as fixture text
  (`include_str!`, corpus walks), take its zip through
  `rut_testkit::package_zip`, or spell `pkgs/<name>/rut` as a consumer
  manifest's `path` row — it never packs or walks a package directory
  by its own path.
- **Shipping**: the package crates ship as git dependencies like the
  engine crates — a crates.io tarball cannot carry the sibling
  `../rut` half (crates.io packaging is out of scope today); a
  consumer who wants `ink::pkg()` aliases `rut-ink` in its own
  `Cargo.toml`. A pure-rut package ships through the registry like
  every package — the source zip is its only artifact.
- **The gates by path**: `crates/rut-testkit/tests/packages_gate.rs`
  (the layout — a `host/` crate iff the row declares host rows — the
  embedded bytes == the packer's bytes, the test door's bytes == the
  packer's, the no-path-reach law, the build-script embed door, the
  retired vocabulary) and the test-home gate walking every
  `pkgs/*/host` like every crate's `src/`.

## Source-only program law: one artifact, source compiles

The source zip is the ONLY package artifact. A program — in the tree, in
the store, on the wire — is source: `rut pack <dir>` writes one
deterministic zip (`rut.jsonc` + `src/` + the whole closure under
`deps/<name>@<fp16>/` with its rows rewritten to point inside),
`rut run` accepts a directory or that `.zip` and compiles it in-process
(there is no run cache), and the store keeps `artifact.zip` under the
bare `<name>@<pin16>` address (meta `format_version` 2). There is no
compiled wire, no `.rutbundle`, no `.rutc`, and no symbol sidecar — no
tool loads IR bytes; the driver's ONE load door is
`rut_driver::Bundle::parse` over a source zip. Do not reintroduce a
compiled lane: new behavior goes through the source zip (see
`docs/src/reference/source-zip.md`).

## Browser drives: use `agent-browser`, not hand-rolled WebDriver

When a task needs a REAL browser (driving the demo playground, the
05-todolist-web page, verifying a tunnel URL, any "open it and check"
acceptance):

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
     browser) and `node tests/e2e-browser.mjs` from
     `examples/05-todolist-web` (node tier + Firefox-WebDriver tier);
   - raw geckodriver + headless Firefox via WebDriver HTTP only when
     EXTENDING those gates, not for ad-hoc drives.

### Practical notes

- The wasm pages boot asynchronously: the playground probes
  `GET /rut.wasm`, the todolist page mounts into `#app` after the glue
  instantiates. Over a tunnel that is a few seconds — poll/snapshot
  again instead of declaring the page broken on the first empty tree.
  The playground's packages are async too: the page renders without
  them first, then fetches the five package zips from jsDelivr at a
  pinned commit sha
  into an in-memory store (`demo/src/lsp/std-pins.ts` names the pins)
  — completion/check light up when the deps panel says `mounted`, so
  wait for that row before judging an `import {` probe.
- Live demo lanes (rf. the READMEs): `demo/scripts/dev-channel.mjs`
  and `examples/05-todolist-web/scripts/dev-channel.mjs` serve the page
  on localhost and print a throwaway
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
2. Builds `rut` and mints a GitHub OIDC token whose audience is the
   repository variable `REGISTRY_ORIGIN`.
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

History: the old repo-wide `std-vNN` cut/publish scripts
(`pack-std.cjs` / `publish-std.cjs`) are deleted; historical tags and
their old assets remain history. The committed `dist/std`/`dist/std-vNN`
mirrors and envelopes are removed (the `myhost.zip` test fixture lives
under `crates/rut-lsp/tests/fixtures/`); the template's committed pins
stay until the registry rollout input cuts them over. The source zip is
the ONLY package artifact — no tool loads IR bytes: there is no
compiled wire, no `.rutbundle`, no `.rutc`, and no symbol sidecar, so
every program and every dep compiles from source with the running
toolchain.

Consumption law: a manifest may declare one canonical `registry` origin
and `deps` rows with a `version` descriptor (`x.y.z`/`x.y`/`x`/`latest`;
exactly one of `path`/`url`/`version`; `dev-deps` path-only). Lock
format version 2 pins registry rows as `{pkg, version, url, sha256}`
and direct url rows as `{pkg, url, sha256}`; version 1 refuses loudly
and plain `rut install` rewrites it. Plain install resolves aliases via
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
  is gone; `file` is the RECORD the scan pushes, the path relative to
  the owning project's `src/` shell — the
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
