# The keyed-package law — a package compiles alone into compiled data (local ids over keys), generics cross as typed IR, and the Linker alone mints program ids

A proposal on `main` at `04e3741d` (re-cited from `31583f0e` after the
engine-surface home, string-accumulation and builtin-async refactors
landed), with Part I of the scope-chain amendment (the three phases A1–A3
below) landed first; it was written on `2e2a7317`, re-read on `31583f0e`,
and re-cited on `04e3741d`. Every citation in this plan is on that tree: the
facts were first read at `0ab879b3`, the commit before the landing, through
seven read-only survey passes, and every `path:line` and count was re-read
on the landed tree after each rebase. The landing renamed the import
vocabulary (`use` → `import`, `graph/uses.rs` → `graph/imports.rs`,
`PackageTable::resolve_use` → `resolve_dep`); the plan spells it as landed.
Nothing was committed for this plan beyond this file.

**Locked decisions** (the author's, answered this session):

| question | decision |
|---|---|
| where a dependency's generic body compiles | in **every consumer that meets it**; the consumer records it under `specializations`; the Linker keeps one body per key |
| how the consumer gets the body | the owner's data carries the generic as **typed IR**; the link half reads **no source and no AST** |
| where code shape is decided | **S — in the compile.** Concrete bodies are lowered inside their package's compile and stored as code over the package's own tables; a consumer lowers its specialization the same way; the Linker only renumbers |
| ids inside `PkgCompiledData` | **local ids**, each referencing a **key stored once** in a table |
| the module in a `NodeKey` | **`ModuleId`**, the owner's row index — kept for performance: a key carries a `u32` there, not a module path; the module path is stored once, in the owner's `modules` row |
| a module's identity | its **file**: `ModuleTree`'s rows are keyed by the **module path** — the file's path under `src/` — and `add_row` records the doubled spelling (`x.rut` beside `x/index.rut`); the stem is a name derived when source spells it (Phase 7) |
| the file's name | **`module_path`**, everywhere the datum is carried — `ModuleSource`, `ModuleTree`'s row, `ModuleRow`, the editor's `Stamp`; *record* names no file, and the stem is a *name* that rides no "path" word (Phase 7) |
| file import cycles | **rejected** — the landed law already refuses them (G7); this plan leaves that as it landed |
| what "serializable" means | **self-contained data**; interned names may stay session-global `IdentId`s |
| ProgramGraph edges | **manifest-driven**: every `deps` row is an edge, every declared dependency is a node |
| what a laid type row stores | its **key and its kind**; a row's label and its `inst` are derived from the key, except a `CaptureCell`/`Derived` row stores its label (K18) |
| a row's provenance | **the key**: `RutType.inst` dies, every reader asks `Types::key_of`, the site that makes a row names its key at `intern_row(kind, key, label)` / `push_row(kind, key, label)` (the label is the site's render through Phase 4, `None` from Phase 5 on), and reuse is by key — confirmed by the author (K18) |
| `respell_self`'s struct row | a **`Derived` row** carrying its source's label — a view a compile derives, no declaration's; confirmed by the author (K18) |
| host row keys | a declared host row's base thunk is its `NodeKey`; a host-async call's four family thunks are keyed by the called row + part (`Start/Yield/Take/Cancel`); an `EngineNative` by its intrinsic table entry; a `reflect_*` host thunk by its `NodeKey`; the registration string is rendered onto `FuncCode.name`+`host`, never a key |
| the compiled data's export surface | `surfaces: Vec<ModuleSurface>` carries own exports, re-export rows, namespace rows, edge visibility and `gated`; `decls` holds own declarations only |
| a compile's data lists | `CompileInputs { deps (declared), closure (reference closure), imports (resolved index) }`; the `PlaceCtx` read doors (`decl`, `template`, `decl_facts`, `registration`, `body_key`) answer a foreign owner out of both lists |

**This plan removes itself.** The author's order: after its last phase, the
plan file is deleted (see "The closing act" at the end of the last phase).

## Amendment — the scope-chain law (applied to this plan)

This amendment supersedes the cited keyed text. **Part I** lands on `main`
first, on its own, in three phases (A1–A3 below); **Part II** amends the keyed
plan's text and executes inside its phases. Where a row of the Part II table
and an older sentence below conflict, the row is the law; nothing is kept
beside it. Every citation was read on `main` `31583f0e` and the keyed plan at
`c0f51c00`, then re-cited on `04e3741d`; the seven programs in the table
below (§Ground truth — the seven programs) were run with `target/debug/rut`
built from `31583f0e`.

**The law.** *A name is resolved where it is written.* Every expression is
walked inside a chain of frames: the frame of the body it belongs to, then the
frame of the body that body is written in, up to a root frame, which asks the
package scope of its own module. Lookup asks the frame in hand; a miss asks its
parent; a miss at a root asks `PkgScope::lookup(in, id)` (levels 1–4); a miss
there is "not found". Nothing else resolves a name.

1. **No body is spliced into another.** The free-function inliner is deleted
   (Phase A1) and every call is an `Op::Call` to a body. It returns only as a
   later plan, and then an inlinee is a root frame of its own inside the
   caller's compiler — call nesting is not source nesting — entered inside
   `in_module`; a stack of frames is that plan's need, not this one's.
2. **A body has one root frame, and a compiler holds one root.** A function's,
   a method's, a lambda's, an `async { }` block's and a field initializer's
   body are each compiled by their own compiler over their own root frame; no
   frame is ever pushed inside another body's compiler. In the keyed end state
   a lambda's or a block's frame is a child frame whose parent is the frame of
   the body it is written in.
3. **A field initializer is a body of its struct — the constructor's body.** A
   record literal is a construction call; an omitted field that has an
   initializer is a call to that body, asked for by the literal; it is compiled
   in the struct's module under the struct's substitution, with no binding of
   any literal site in scope. It is asked for only by a literal that omits the
   field. Its body is keyed by the FIELD DECLARATION's node — `BodyKey::Node
   { node: NodeKey(the field's declaration), type_args: the struct's }` — so a
   lambda written in the initializer keys its own node and never the
   initializer's (the base keeps `FnKey::FieldInit { owner, init }` and
   `FnKey::Lambda` apart for the same reason).
4. **One walk, one fallthrough.** `FnScope::lookup(name)` walks frame,
   parent, grandparent…, answering a `LocalRef { up, binding }` beside the
   found frame's `Local` record (the seven local-only questions read its
   type, cell and origins; `up` is the frame distance); a miss in every frame
   is the caller's fallthrough — `PkgScope::lookup(module, name)` where
   `module` is the walk's current module (never inside the lookup); the miss
   keeps today's diagnostic and hints (`PkgScope::miss_hint`). The seven
   local-only questions keep asking `FnScope` and never the package scope.
5. **A capture is a finding.** A `LocalRef` with `up ≥ 1` is a capture of the
   body whose IR holds it. A body's captures are its distinct ancestor
   references in first-reference order over its whole IR tree — a reference
   `{ up: k }` found at nesting depth `d` below the body (inside a nested
   `Lambda`/`AsyncBlock` IR) is an ancestor reference of the body iff `k > d`,
   and counts as `{ up: k - d, binding }` (the pass-through capture: the
   middle lambda of `nested(start)` captures `n` for the inner one). No list of
   captures is recorded, handed, or keyed by `fid`.
6. **A binding has an identity.** `FnScope::bind` mints `BindingId` — the
   binding's ordinal in its body's bind order. Typed IR references a binding
   only as `LocalRef { up, binding }`, never by name; `TypedIr.bindings` is
   indexed by `BindingId`.
7. **Promotion is a query over the IR** (D13, unchanged in substance). Binding
   `X` of body `B` is cell-backed iff `X` is not the receiver, `is_ref(ty_X)`,
   `X` is referenced from a descendant body's IR or inside a `for..of` body,
   and `X` is assigned somewhere in `B`'s IR tree. A `for..of` loop variable
   keeps its own rule: cell-backed iff a non-destructured header's loop body
   references it (`body/loop.rs:318-323`).
8. **A cell is keyed by the binding it holds.** `TypeKey::CaptureCell { body:
   BodyKey, binding: BindingId }`, kind `Struct { fields: [ { name: X's name,
   ty: ty_X } ] }`, stored label `#cell@{name}@{binding}`. `BodyLocal`,
   `BodyLocalRole`, `push_local` and the cell counter do not exist. K18's
   stored-label exception covers `CaptureCell` and `Derived`.
9. **A cell lives in one compile.** Only the lowering of `X`'s own body mints
   its cell, so `Types::place(CaptureCell)` answers from the compile's table or
   is `PlaceError::NotPlaced`; there is no foreign re-lay. Two compiles that
   lower one body mint equal keys — `BindingId` is the owner's recorded ordinal
   — and the Linker folds them.
10. **Typed IR names bindings, not cells.** A node's type is a `TypeKey`, and
    it never spells a capture cell: `TypeKey::CaptureCell` names the cell's
    OWN row (amendment decision 8), minted only by its body's lowering. A
    capture's type in IR is the binding's value type; whether the capture
    carries a cell is lowering's decision (amendment decision 7).
11. **One current module.** The walk's module (`Flow`) remains the only home of
    "the module in hand"; a body is compiled `in_module` its declaration's file.
12. **The root frame owns its body's capture law** (the fused walk, Part I). The
    two pre-pass sets and the cell counter ride the frame beside its bindings
    and poison set — the capture-law state is not a capsule (Part I's A2 moves
    it onto the frame and deletes the `Captures` type); a body is never bound
    before its law is set.
13. **A child body is compiled when its parent reaches it** (the keyed end
    state). No instantiation is queued for a lambda or a block and no signature
    or capture list is recorded on `Build` or `ProgramBuild`; a nested body met
    again in the same compile (`Build::body_of`) reuses the `LocalBody` already
    defined.
14. **The judges.** Phase A1: every existing suite's results do not move; the three fixed programs print their pinned new values. Phase A2: the bytes do
    not move. Phase A3: the bytes move only for the two shapes it names. Part
    II: the keyed plan's own — `FuncCode` equality per body, a nested body
    compared where its parent's lowering defines it.

### Current situation — the old law: the scope in hand

**The old law.** A name is resolved in whichever `FnScope` the compiler in
hand carries, and each `FnCompiler` carries exactly one (`body/mod.rs:123`,
`body/fn_scope.rs:67-70`). Three things follow, and all three are on `main`
today:

1. A child body (a lambda, an `async { }` block) is compiled by a **new**
   compiler whose scope knows nothing of its parent; the parent hands over a
   list of captures through `Build` (`body/closure.rs:67-129`,
   `body/compile.rs:465`).
2. Two things are compiled **inside the caller's** compiler and so in the
   caller's scope, under the caller's capture law: an inlined free function
   (`call/inline.rs:491-532`) and a struct field initializer
   (`body/record.rs:174-175`).
3. An `async { }` block's body gets no capture law at all
   (`asyncfn/block.rs:207-236` — no pre-pass).

Six programs print the wrong value (§Ground truth E1–E6); a seventh carries a
capture parameter its body never reads (E7). Three of the six come from the
inliner, two from the field initializer, one from the async block. The
binding table is one flat list: `FnScope` is one body's locals with no
parent (`body/fn_scope.rs:67-70`); a block scope is `mark`/`unwind` on that
one list (`:100-108`). Its own doc already calls it "level 0 of the scope
chain" (`:1-7`) — the chain exists in prose, not in data. The chain to the
package scope is spelled by the caller, once (`body/path.rs:79` then `:113`):

```rust
if let Some(l) = self.fn_scope.lookup(name).cloned() { … return Ok(Some(l.ty())); }
// levels 1–4 — one question, the precedence in the levels
let binding = self.pkg_scope.lookup(self.module(), name);
```

Seven more sites ask `FnScope` and never the package scope (repo grep, 8
`fn_scope.lookup(` calls in all): `call/field.rs:152`, `call/dispatch.rs:19`,
`asyncfn/block.rs:51`, `closure.rs:73`, `assign.rs:48`, `assign.rs:187`,
`path.rs:232`.

**The capture hand-off.** For `let b = Box2::new(1); let g = function () ->
i32 { … b … }; b = Box2::new(2); g()` (`crates/rut-driver/tests/if_expr.rs:267-285`,
returns 2), `b` travels: a pre-pass walks the function's AST and collects two
name sets, `captured` and `assigned` (`body/capture.rs:61-89`); `bind_local`
promotes `b` and mints the hidden record `#cell@b@0` from a counter
(`capture.rs:103-137`); at the lambda, `referenced_names` walks the lambda's
AST and copies each name looked up in the **parent's** scope into a `Capture`
(`capture.rs:145-158`, `closure.rs:67-101`); `build.record_lambda(fid, caps)`
keys the list by the lambda's instantiation (`closure.rs:126-130`); the drain
compiles the lambda with a new `FnCompiler` and binds each capture as a
hidden trailing parameter (`compile.rs:493`, `:465`, `:541-575`); and
`Op::MakeClosure { func: fid, argv }` passes the parent's registers in the
recorded order, with nothing checking the two sides agree.

**The inliner splices a second body into the caller's compiler.** At a call
to a small free function the compiler skips the call and compiles the callee's
statements in the **caller's** compiler, the callee's parameters bound to the
argument registers (`call/free.rs:288-296`, `call/inline.rs:491-532`). The
callee qualifies if it has a body of at most 24 statements, is not `async`, is
not already being inlined in the same chain, the depth is under 4, and no
parameter is interface-typed (`call/inline.rs:440-467`); the attempt is
speculative — on failure its diagnostics are rolled back and an ordinary call
is emitted (`:538-546`). Methods are never inlined (`try_inline_method`
returns `false`, `:394-422`). Its state is the `Splice` capsule (`:10-42`),
read by the `return` lowering (`stmt.rs:280`) and by one arm of
`read_single_name` (`path.rs:80-86`). The module is switched to the callee's
(`call/free.rs:293`); the scope and the capture law are not.

**A field initializer is struct code, compiled in the caller's frame.** A
struct field may declare an initializer:

```rut
const k = 100;
struct S { cb: function () -> i32 = function () -> i32 { return k; }; }
function make(k: i32) -> S { return S { }; }
```

The model is the construction call: `S { }` is `S::new()` — a literal is a
call on the struct, and the initializers are that constructor's body. The book
already says so: "the initializer is struct code, not a caller-visible hole in
the shape" (`docs/src/reference/structs.md:112-113`) and "Field initializers
run for omitted fields" (`:128`). Today the initializer's **expression** is
compiled by the function writing the literal, once per literal that omits the
field (`record.rs:167-180`):

```rust
let saved = self.env.see_as(struct_subst.clone(), Some(sty));
let t = self.in_module(init.file, |this| this.compile_expr(init.value, Some(*fty)));
```

The struct's substitution and the initializer's own file are swapped in; the
scope is not. So the initializer's lambda captures whatever local of the
literal site shares a name with its free names (`closure.rs:73`), and two
literal sites record two different capture lists for one lambda body (E1,
E2) — the compiler contradicts its own book.

### Ground truth — the seven programs

Run this session with `target/debug/rut` built from `31583f0e`; abridged to
the deciding statements; `crates/rut-driver/tests/scope_roots.rs` (Phases
A1 and A3) carries them as tests.

| # | program (abridged) | on `31583f0e` | after | fixed by |
|---|---|---|---|---|
| E3 | `g(k: i32) { return f() + k; }` with `f` inlined, `f` returns the const `k` | `10` | `105` | Phase A1 |
| E4 | `f` from `./util` inlined into a `main` that has a local `k` | `14` | `107` | Phase A1 |
| E6 | an inlined `pick` whose closure writes a captured local (`pick_big`, not inlined, is the control) | `z` (`b`) | `b` | Phase A1 |
| E1 | a field-initializer lambda returns the module const `k`; the literal is written inside `make(k: i32)` | `5` | `100` | Phase A3 |
| E2 | the same initializer reached from a second literal site in one program | `0 5` | `100 100` | Phase A3 |
| E5 | an `async { }` block whose closure reassigns a block-local, read after the call | `1` | `5` | Phase A3 |
| E7 | over-capture: the lambda's own `outer` shadows the parent's | `lambda@0([i32])` | `lambda@0()` | Part II flip |

The costs, stated once: a small helper is a real frame again (the
`mix64`-shaped hash helpers the inliner was built for); a stack trace names
every call; a helper with an interface-typed parameter dispatches through the
vtable, in this plan and in the keyed plan; a literal pays one call per
omitted field that has an initializer. No gate asserts time. The pins that can
move are named in Phases A1 and A3.

### Part I — on `main` first (independent of the keyed plan)

#### Phase A1 — the free-function inliner is deleted (the results do not move)

**Scope:** `crates/rut-compiler/src/pkg/body/{mod.rs, stmt.rs, path.rs,
tyenv.rs, call/{mod.rs, free.rs, inline.rs → inherent.rs}}`,
`crates/rut-compiler/tests/{capsule_gate.rs, body_home_gate.rs}`,
`crates/rut-driver/tests/{inline_abi.rs → call_abi.rs, stack_trace.rs,
compile_bytes.rs, scope_roots.rs (new)}`.

**Law in this phase:** amendment decision 1. Nothing is repaired: the second body stops
being compiled in the caller's compiler.

1. `call/inline.rs` is renamed `call/inherent.rs` and keeps only
   `compile_inherent_call` (`:58-378`) minus its `try_inline_method` call
   (`:334-343`). Deleted: `Splice` (`:10-42`), `try_inline_method`
   (`:380-422`), `try_inline_free_fn` with its doc (`:424-548`).
   `call/mod.rs:9` names the new file; `:16` (`pub(crate) use
   inline::Splice;`) is deleted.
2. `call/free.rs:288-296` is deleted; the lane falls through to the `Inst` and
   the call it already builds (`:298-…`). Every call to a free function is an
   `Op::Call`.
3. The two readers die with the capsule: the `self_reg` arm of
   `read_single_name` (`path.rs:80-86`) and the `ret_target` branch of
   `compile_return` (`stmt.rs:280`) — a `return` has one shape again.
   `FnCompiler` loses `splice` (`mod.rs:51`, `:99`, `:132`).
4. `TyEnv::splice_frame` (`tyenv.rs:293`) and `TyEnv::restore` (`:320`) are
   deleted with their last callers; the module doc (`:4`) loses their names.
5. Gates re-pinned in the same change: `capsule_gate.rs:19-35` drops
   `("pkg/body/call/inline.rs", "Splice")` (`CAPSULES: [(&str, &str); 14]`),
   and AGENTS.md's stage-capsule list drops `Splice` with it (Part I
   edits AGENTS.md in each of its phases — the list never names a capsule
   the tree no longer has);
   `:300-313` drops `"splice"` (`FN_COMPILER_FIELDS: [&str; 10]`);
   `body_home_gate.rs:89-90` becomes `call/inherent.rs` — "an inherent method
   call on a concrete receiver"; its `:264-265` row follows the rename.
6. Tests:
   - `inline_abi.rs` is renamed `call_abi.rs`.
     `mix64_shaped_free_fn_flattens` (`:101-119`) is replaced by
     `a_small_free_fn_is_a_call`: the same program, and `main.code` contains an
     `Op::Call` and none of `mix64`'s own ops; `mix64` is its own `FuncCode`
     (`fn_named(&p, "mix64").is_some()`). The other three tests are unchanged.
   - `stack_trace.rs`:
     `capture_reflects_the_pipelines_frames_the_inline_law` (`:341-352`) is
     replaced by `capture_names_every_call` — the same program, two frames,
     `t.name(0) == "tiny"`, `t.name(1) == "main"`, frame 0's line and col the
     capture site in `tiny`. The header's inline-law bullet and house-style
     note (`:16-22`) now say every call is a frame. The `pad` helper and its
     ten uses stay: their frame counts never depended on the inliner.
   - `compile_bytes.rs`: the nine digests are re-pinned; the delta is written
     beside each (the small helpers are `Op::Call`s with their own
     `FuncCode`s).
   - New `crates/rut-driver/tests/scope_roots.rs`, the `run_main` shape of
     `crates/rut-driver/tests/if_expr.rs:36`, pinning the three programs the
     inliner broke — the contract its later return must keep:
     `a_free_fn_does_not_see_its_callers_locals` (E3, `105`),
     `a_free_fn_from_another_module_keeps_its_own_names` (E4, `107`, a two-file
     `rut_testkit::Scratch` as `modules.rs:319-339` does),
     `a_free_fns_closure_keeps_its_captured_writes` (E6, `pick(..) == "b"`).
7. **Fuel pins.** A fuel budget that trips under this phase is raised to the
   smallest value that passes, with the comment `// calls are real frames since
   the inliner was removed`. A result that differs is a bug in the deletion,
   never a pin to move.

**Dies:** `Splice`, `try_inline_free_fn`, `try_inline_method`,
`TyEnv::splice_frame`, `TyEnv::restore`, the `self_reg` arm and the `return`'s
inline target. **Judge:** every existing suite's results in `-p rut-driver`, `-p rut-vm`, the
book blocks and the examples are unchanged; the three programs
it fixes print the values `scope_roots.rs` pins.

#### Phase A2 — a body's frame owns its bindings and its capture law (the bytes do not move)

**Scope:** `crates/rut-compiler/src/pkg/body/{fn_scope.rs, capture.rs,
mod.rs, compile.rs, loop.rs}`, `crates/rut-compiler/tests/{capsule_gate.rs,
body_home_gate.rs}`.

**Law in this phase:** amendment decision 12. `Captures` moves onto the one frame a body
has; no behavior moves.

1. `FnScope` (`fn_scope.rs:67-70`) gains `law: CaptureLaw` and `cells: u32`
   (`CaptureLaw::default()` and `0` in `new()`), and one door,
   `set_law(&mut self, CaptureLaw)`, replacing the top frame's law.
2. `Captures` (`capture.rs:41-138`) is deleted: its two sets and its counter
   move onto `FnScope`; `pre_pass` becomes a free function answering a
   `CaptureLaw`, and `promotes` and `mint_cell` become `FnScope` doors with
   their bodies verbatim. `CaptureLaw` is the two name sets the pre-pass
   fills — `pub(crate) struct CaptureLaw { pub captured: HashSet<IdentId>,
   pub assigned: HashSet<IdentId> }` in `fn_scope.rs` — and `promotes(name)`
   tests both (the `is_ref` half stays at `bind_local`); the keyed plan's flip
   (Phase 3) replaces it with `lower::frame::law(ir, takes_self) -> CellLaw` over bindings.
3. The eight `captures` sites re-spell, nothing else: `compile.rs:293`, `:531`
   become `c.fn_scope.set_law(capture::pre_pass(…))` (the law lands where the
   pre-pass ran, so row order is untouched); `fn_scope.rs:211`, `:260`
   `self.captures.promotes` → `self.fn_scope.promotes`; `:214`, `:263`
   `self.captures.mint_cell` → `self.fn_scope.mint_cell`; `loop.rs:320`
   `self.captures.is_captured` → `self.fn_scope.is_captured`; and
   `loop.rs:322-324` `self.captures.mint_cell(..)` → `self.fn_scope.mint_cell(..)`
   (the for..of variable's cell — the one call split across lines).
4. `FnCompiler` loses `captures` (`mod.rs:91`, `:130`); `use
   capture::Captures` (`:53`) dies.
5. Gates re-pinned in the same change: `capsule_gate.rs:19-35` drops
   `("pkg/body/capture.rs", "Captures")` (`CAPSULES: [(&str, &str); 13]`),
   and AGENTS.md's stage-capsule list drops `Captures` with it;
   `:300-313` drops `"captures"` (`FN_COMPILER_FIELDS: [&str; 9]`);
   `body_home_gate.rs:121-122` re-describes `capture.rs` ("the capture law's
   fn-level pre-pass and its creation-site scan"), `:225-226` re-describes
   `fn_scope.rs` ("one body's frame: bindings, poison set, capture law and the
   cell counter").

**Dies:** the `Captures` capsule. **Judge:** `compile_bytes` (as re-pinned in
Phase A1) and every lambda suite are byte-identical — the same pre-pass runs
over the same body in the same env, and the counter is per compiler as it was.

#### Phase A3 — a field initializer is a body of its struct; an async block gets its law (E1, E2, E5)

**Scope:** `crates/rut-compiler/src/pkg/{state/mono.rs, mono.rs}`,
`crates/rut-compiler/src/pkg/body/{record.rs, compile.rs, asyncfn/block.rs}`,
`crates/rut-compiler/src/pkg/{scope/decls.rs, declare/collect.rs}`,
`crates/rut-driver/tests/{scope_roots.rs, compile_bytes.rs}`.

**Law in this phase:** amendment decisions 2, 3 and 12. Required by Phase A2
(`set_law`), not polish.

1. `FnKey` (`pkg/state/mono.rs:8-28`) gains `FieldInit { owner:
   InPkg<AnyHandle>, init: InPkg<AnyHandle> }` — the struct's declaration node
   and the FIELD DECLARATION's node (`FieldDeclNode { .., name, ty, init:
   Option<ExprRef> }`, `crates/rut-ast/src/ast/item/record.rs:177-186`; its
   `init` is the initializer expression, `Some` at both call sites — no
   `AnyHandle`→`ExprRef` door exists, the node is read through its own file's
   `Ast`). `inst_decl` answers `None` for it as for `Lambda` (`:75-82`);
   `inst_name` renders `<struct>$init.<field>` beside the method spelling
   `<struct>$<method>` (`pkg/mono.rs:70-89`) — `<field>` is that declaration
   node's `FieldDeclNode.name`.
2. The omitted-field arm of the record literal (`record.rs:167-180`) asks for
   that body and calls it (§Expected behaviour): `Inst { key:
   FnKey::FieldInit { .. }, subst: struct_subst, iface_origins: vec::[] }`,
   `ensure_inst`, then `compile_queue` — the `async { }` block's own precedent
   (`asyncfn/block.rs:83-109`) — and an `Op::Call` with no arguments into a
   register typed `fty`. `env.see_as(struct_subst, Some(sty))` and the
   `in_module(init.file, ..)` wrapper at the site (`:172-176`) are deleted: the
   body owns them.
3. `compile`'s dispatch (`compile.rs:41-63`) gains `FnKey::FieldInit { owner,
   init }`, compiled as the lambda lane compiles a lambda (`compile_lambda_fn`,
   `:449-637`): a new `FnCompiler` in the initializer's file, `TyEnvIn { subst:
   inst.subst, self_ty: Some(the struct under that substitution),
   current_struct: Some(the owner's name), .. }`, the field's type read through
   `record_field_list`'s door for that struct and field (that door now
   carries each field's declaration node beside its type: its local
   `DataDecl.fields` tuple gains the `InFile<Handle<FieldDeclNode>>` —
   `pkg/scope/decls.rs` and `pkg/declare/collect.rs` in this phase's scope),
   `let init_expr = init.get(ast).init.expect("an initializer field has one")`;
   `c.fn_scope.set_law(capture::pre_pass(…, init_expr))`, no parameters,
   `compile_expr(init_expr, Some(fty))` then `Op::Ret`, and `FuncShape { name,
   params: [], ret: fty, n_captures: 0 }` into `c.finish(fid, shape)`. An
   initializer that constructs its own struct is an ordinary recursive call:
   `ensure_inst` answers the fid already reserved for the body in progress.
4. `compile_async_block_fn` (`asyncfn/block.rs:173-289`) sets its law with one
   statement before its binds (`:233-236`):
   `c.fn_scope.set_law(capture::pre_pass(…, ExprRef::Block(body)))` — **the
   first law this body has ever had**; the E5 fix.
5. Three tests join `scope_roots.rs`:
   - `a_field_initializer_resolves_in_its_structs_module` — E1, `100`;
   - `a_field_initializer_is_one_body_at_every_literal_site` — E2, `100 100`,
     and the program names exactly one `FuncCode` for the initializer;
   - `an_async_block_promotes_its_own_captured_bindings` — E5, the harness of
     `async_basics.rs:33-120` (`setup`, `run_loop`; the
     `create_logger`/`logger_log`/`launch_future` fixture is at `:146-217`),
     the sink holding `r=5`.

**What moves, and only this:** a literal that omits an initialized field emits
one `Op::Call` per such field, and each struct substitution gains a `FuncCode`
per initializer its literals ask for; an `async { }` block with a closure site
promotes its bindings. A diagnostic raised inside an initializer is reported
once, at the initializer's own span in the struct's module (today once per
literal site, under the site's module) — any pin on the old position is
re-pinned. `record_literals.rs` and `field_laws.rs` keep every result; a directly
nested recursive initializer stops tripping `expression nesting too deep`
(`pkg/body/flow.rs:99`) and becomes the run-time self-recursion it is. The
cross-package refusal (`record.rs:150-153`) is unchanged in Part I.
`compile_bytes.rs` is in this phase's scope for ONE digest:
`bytes_generic_fn_and_method_called`'s `generic_fns` (`909b77338da95c5c`)
moves — its fixture declares `struct Bag { n: i64 = 0; }` (`:217-233`) and
`Bag {}` now calls the `Bag$init.n` body — so it is re-pinned with that
delta written beside it; the other eight digests hold.

### Part II — the keyed plan

The rows below replace the cited keyed text outright; nothing is kept beside
it. Part II executes inside the keyed phases named in the last table, under
those phases' own gates; the keyed plan's shadow judge is the judge throughout.

| at | the plan says | it says instead |
|---|---|---|
| `:27`, `:508`, `:1937`, `:1962`, `:2523` | a `BodyLocal`/`Derived` row stores its label | a `CaptureCell`/`Derived` row stores its label |
| `:405-412` | a capture cell is `BodyLocal { body, role: Cell, local, ordinal }`; `push_local` assigns the ordinal | a capture cell is `CaptureCell { body: BodyKey, binding: BindingId }` — the cell of binding `binding` of body `body`; `body` carries the node and its substitution, `BindingId` is the owner's recorded bind ordinal, so two consumers lowering one body derive one key and the Linker folds it; a cell is one `Types::intern_row(kind, key, Some(label))`; there is no `Synthetic { pkg, ordinal }` and no counter |
| `:534`, `:548`, `:550-552` | label row and `#cell@x@0` | `CaptureCell { body, binding }` → stored; labelled `#cell@x@{binding}` |
| `:591-592`, `:1075`, `:2698-2700`, `:4255-4256`, `:4466` | `push_local(kind, body, role, local, label) -> (TypeKey, TypeId)`, the per-body counter | deleted; the `Keys` doors stay three (default decision 28) |
| `:782` | `Lambda` carries "the captured and the assigned sets" | `Lambda` carries its source `NodeKey` and its typed IR; after the flip its captures are derived by `frame::captures(ir)` (amendment decision 5's depth rule); until then it carries `captures: Vec<LocalRef>`, the walk's own list |
| `:785` | `AsyncBlock` carries "captured locals" | the block's typed IR; its captures are its ancestor `LocalRef`s |
| `:1887`, `:1973`, `:3142`, `:3521`, `:3525`, `:4549` | `BodyLocal` | `CaptureCell` |
| `:1971` (default decision 27) | `BodyLocal` (capture cell) resolves by its key | `CaptureCell` answers from the compile's own table or is `PlaceError::NotPlaced`; no foreign re-lay (amendment decision 9) |
| `:2284-2288` | `BodyLocal { body, role, local, ordinal }`, `BodyLocalRole` | `CaptureCell { body: BodyKey, binding: BindingId }`; `pub(crate) struct BindingId(pub u32)` is defined here (it moves from `typed/ir.rs`, `:2375`); `BodyLocalRole` is deleted |
| `:2357-2360` | `stored_label` over `BodyLocal`/`Derived` | over `CaptureCell`/`Derived` |
| `:2389`, `:2453` | `Recorder::bind(binding, name, ty)`, "name from the Let/param payload" | `BindingId` is minted by `FnScope::bind` in bind order; `Recorder::bind` records the `Local`'s `{ binding, name, ty }` |
| `:2422`, `:3183` | `TypeExpr::BodyLocal { .. }` in the structural mirror | deleted — typed IR names bindings, never cells (amendment decision 10) |
| `:2716-2721` | the `place` arm that calls `place_body_local` | `TypeKey::CaptureCell { .. } => Err(PlaceError::NotPlaced)` |
| `:2738` | `place_kind` copies a placed `BodyLocal` label | the `BodyLocal` clause is deleted |
| `:2748-2751` | `place_body_local` and its comments | deleted |
| `:3156-3157` | capture cells keyed "from the per-body counter (`pkg/body/capture.rs:125`)" | capture cells keyed `CaptureCell { body, binding }`, read off the `Local` at `mint_cell` |
| `:3219-3220` | the `Lambda` node records "captured/assigned sets from `captures.pre_pass`" | the `Lambda` node records its IR and, until the flip, `captures: Vec<LocalRef>` (the walk's list, reshaped; until Phase 3, the flip) |
| `:3245-3246` | `typed_ir.rs` fixture "lambda with captures" | "a lambda whose references to its capture parameters are recorded as ancestor `LocalRef`s" |
| `:3297`, `:3346-3350` | the shadow's private `Captures`; "`Captures` splits: the pre-pass sets stay with typecheck…" | `Captures` is gone (Part I); the pre-pass dies at the flip — D13 is `lower::frame::law(ir, takes_self)` |
| `:4202` (D13) | inputs "`is_ref(ty)` ∩ the captured ∩ the assigned sets"; sites under `capture.rs` | inputs per amendment decision 7, computed by `lower::frame::law`; sites `lower/frame.rs`, `lower/lambda.rs` |
| `:4174-4176` (its `capture.rs:103-108` citation), `:4420-4424` (M11) | "compile once per enclosing substitution: `Inst { key: FnKey::Lambda, subst }`" | a nested body is typed and lowered when its parent's walk reaches its node — once per enclosing substitution by construction; no `Inst` is queued for it |
| `:443-446`, `:1902-1905` | "the callee may be inlined there and the inlined calls bind directly. That is the only static dispatch for interface-typed parameters" | no body is spliced into another: a call through an interface-typed parameter is indirect (`CallI`) in the callee's one body; per-call-site cloning is a later optimization, not this plan's |
| `:764-765` (T4) | "…same-package non-generic callees and generic-template callees are inlined from their recorded typed IR/template" | every callee is an `Op::Call` to a body: a same-package non-generic callee's (lowered once from its recorded typed IR), a generic callee's specialization, a foreign callee's row |
| `:800`, `:4205` | "the nineteen per-body decisions … (D1–D18 …)"; the D16 row | seventeen decisions, D1–D18 without D16; the row is deleted |
| `:807`, `:2789`, `:3297`, `:3346`, `:4427` | `Splice` in the capsule lists | `Splice` is gone (Part I, Phase A1) |
| `:1345` | "the inliner reads same-package callee IR from `Build::body_ir` and generic callees from `Build`'s template table; foreign non-generic callees stay indirect calls" | no body reads another's IR: each root lowers from its own, a generic callee's specialization from the template table |
| `:1925`, `:3421` | origins twins citing `call/inline.rs:325-331` | `call/inherent.rs:293-301` (the lane moved; the loop base spells at `inline.rs:326-334`, 33 lines up once A1 deletes `Splice`) |
| `:3275`, `:3292` | `call/ … fn_value · inline (D16)`; "inliner (D16)" | without the `inline` lane and the inliner |
| `:3395`, `:3430-3438` | "the inliner's interface-parameter refusal die"; Phase 4 step 4 "The call site becomes the specialization site … such a callee is inlinable on the same terms as any other" | origin minting dies; there is no inliner. The call site asks and nothing is spliced: a callee with an interface-typed parameter is one body called with `Op::Call`, its interface-typed calls are `CallI`, whatever its size |
| `:1713`, `:3626` | planned test `an_inlined_call_site_binds_the_member_directly` | `a_callee_with_an_interface_parameter_keeps_its_indirect_calls` |
| `:3401` | scope `call/{free,inline,path}.rs` | `call/{free,inherent,path}.rs` |
| `:2047`, `:3201-3203`, `:3377`, `:4426` | `CAPSULES[15]`, `FN_COMPILER_FIELDS[11]`, "11 → exact 12", "12 → exact 9", "eleven fields" | `[13]`, `[9]`, "9 → exact 10", "10 → exact 9" (the nine are unchanged: `captures` and `splice` are already absent), "nine fields"; `:3732` (9 → 10) is unchanged |

**The field-initializer lane is replaced whole** (amendment decisions 2 and 3). An
initializer is a body, `BodyKey::Node { node: NodeKey(the field's
declaration), type_args: the struct's }` (`FieldRow { key: NodeKey (the
field's declaration), .., init: Option<NodeKey> (the initializer expression) }`).
Its typed IR is a template over the struct's `GenericParamKey`s (none for a
non-generic struct), made by `templates::typecheck` for EVERY struct's
initializer bodies — exported or not, generic or not — and it is never a
`bodies::run` root: there is exactly one way an initializer body is lowered.
A literal's omitted field is a call to that body — asked at the site,
specialized by `templates::specialize` with the struct's `type_args`, and the
call site is where the specialization is asked for. Crossing is a body row and
a template in the closure, nothing else. Consequently:

- `FieldDefaultIr`, `FieldRow.default`'s payload (it becomes `Option<NodeKey>`,
  the initializer EXPRESSION's node — "this field has an initializer"; the
  BODY is keyed by the field's declaration node, amendment decisions 3), `pkg/field_defaults.rs` and its stage, `PlaceCtx::own_field_default`,
  `CompileInputs::field_default` and `PkgCompiledData::field_default`, the
  `Build` field-default doors and `field_default_active`,
  `Lowerer::lower_inline` and the `field-default cycle` diagnostic are deleted.
  A recursive initializer is an ORDINARY recursive call (Part I, Phase A3 step
  3): the same-key early return of `templates::specialize` answers its own
  reserved `LocalBody`, exactly as for a recursive function — directly
  (the nested spelling), through another initializer, or through a function.
  The cycle guard refuses only a generic recursion on different arguments.
  Base loops forever on such a program at run time today; the plan keeps that —
  recursion is the program's own, not a compile-time expansion.
- The template closure is seeded from K6's four root sets — the initializer
  bodies of every struct's field rows (the compile's own template table, not
  `Build::field_defaults()`), the exported generic functions, every declared
  struct's public bodied generic methods, and the generics an own body root
  may specialize; `snapshot` ships that closure.
- `place_decl`'s two default branches collapse: a placed `Decl` lays its
  fields' types; initializers are never placed, they are called.
- The tests keep their scenarios: `a_field_initializer_lambda_specializes_per_struct_args`
  and the `templates.rs` field-initializer tests specialize the initializer
  body per struct `type_args`; the cross-package-default refusal pin flips to
  the carried behavior, as the plan already says (`record_literals.rs:288-308`).

Also in this phase: Phase 0 of the keyed plan gains the files Part I moved to
its re-cite list (`body/fn_scope.rs`, `body/capture.rs`, `body/compile.rs`,
`body/record.rs`, `asyncfn/block.rs`, `call/free.rs`, `call/inherent.rs`,
`tyenv.rs`, `mod.rs`, `state/mono.rs`, `mono.rs`, the two gates), and
§Contracts gains the shapes below.

```rust
// crates/rut-compiler/src/typed/ir.rs — additions
// `LocalRef { up, binding }` is §Contracts' (typed/ir.rs); Kind::Path (a local), Kind::Assign's
// place (a binding), Kind::Self and Kind::ForOf's loop variable carry one; no Kind carries a local's name.
// crates/rut-compiler/src/pkg/lower/frame.rs — a body's frame. Phase 2 Part B lands BindingPlace,
// FrameMark, Frames and its doors; Phase 3 (the flip) lands CellLaw, law(ir, takes_self) and captures(ir).
pub(crate) enum BindingPlace { Reg { reg: u16, ty: TypeId }, Cell { reg: u16, cell: TypeId, ty: TypeId } }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FrameMark(pub u32);   // the stack's height before a push; `pop` unwinds to it
/// one body's cell law (Phase 3): which of its bindings are cell-backed — amendment decision 7 over its IR tree.
/// It replaces Part I's name-set CaptureLaw (fn_scope.rs) at the flip, when capture.rs dies; the two
/// never coexist under one name.
pub(crate) struct CellLaw { /* private: the cell-backed BindingIds, in bind order */ }
pub(crate) struct Frames { /* private: Vec<Frame> */ }
// Frame { body: BodyKey, places: Vec<BindingPlace> /* indexed by BindingId */,
//          captures: Vec<(LocalRef, BindingPlace)> /* one row per capture, in order */, law: CellLaw /* Phase 3 */ }
impl Frames {
    pub(crate) fn push_root(&mut self, body: BodyKey, law: CellLaw) -> FrameMark;    // Phase 3: law = frame::law(ir, takes_self). In Phase 2 Part B the shadow's push_root(body) takes no law — the WALK's verdicts stand in: Frames::bind reads the walk's keyed CaptureCell rows (the phase's text)
    pub(crate) fn push_child(&mut self, body: BodyKey, captures: Vec<(LocalRef, BindingPlace)>, law: CellLaw) -> FrameMark; // Phase 3's shape (law = frame::law(child_ir, ..)); the frame in hand is the parent; the child's capture parameters are already reserved. In Phase 2 Part B neither push_root nor push_child takes a law — the walk's verdicts stand in
    pub(crate) fn pop(&mut self, mark: FrameMark);
    pub(crate) fn bind(&mut self, binding: BindingId, place: BindingPlace);                  // the frame in hand
    pub(crate) fn place(&self, r: LocalRef) -> &BindingPlace;
    // place(r): up == 0 -> the frame in hand's places[r.binding];
    //           up >= 1 -> the frame in hand's `captures` row whose LocalRef is r — the CHILD's capture
    //           parameter (a register of the child's own Code), never a register of the parent's
}
pub(crate) fn law(ir: &TypedIr, takes_self: bool) -> CellLaw; // Phase 3, amendment decision 7 over one body's IR tree: the receiver is `params[0]` when the declaration takes self (in Phase 3 the caller reads it off the body's declaration node — its first parameter is `self`, `PkgScope::is_self_param` as `call/free.rs:380-384` asks; from Phase 5 `DeclSpec::Method.takes_self`); `is_ref(ty)` is `keyed/key.rs`'s `is_ref(&TypeKey) -> bool` — false for a primitive/`nil`/`Fn` key, true for every other key (the rule `repr_of`/`is_ref` apply today, crates/rut-ir/src/types/table.rs:65-82)
pub(crate) fn captures(ir: &TypedIr) -> Vec<LocalRef>;  // Phase 3: amendment decision 5 — distinct ancestor references, first-reference order over the
// whole IR tree; a reference {up: k} at nesting depth d counts iff k > d, as {up: k - d, binding}
// lower/lambda.rs and lower/async/block.rs reserve the child's declared parameters FIRST, then one
// capture parameter per captures(ir) entry in order (new_reg(cell_ty) for a promoted capture,
// new_reg(ty) otherwise) BEFORE push_child — the child's own capture BindingPlace is Cell { reg,
// cell: ty_cell, ty } for a promoted capture (cell = the cell row CaptureCell { body: parent_body,
// binding }) and Reg { reg, ty } otherwise; the parent emits Op::MakeClosure's argv entry i for the
// i-th capture r as the local's VALUE: for a promoted (cell) capture, the cell's register (place(r)'s
// Cell.reg); for a non-promoted capture, a fresh READ of that local into a new register (the base's
// `read_local`: new_reg(ty) + the D1 move/GetF) — never the binding's own register, so register
// numbering equals the base's.
```

| keyed phase | what this amendment adds there |
|---|---|
| **1** (keys; bytes do not move) | `Local` gains `binding: BindingId`, minted by `FnScope::bind` in bind order (one counter per frame). `mint_cell` keys its row `TypeKey::CaptureCell { body, binding }` through `Types::intern_row(kind, key, Some(label))` (reused by key over `Keys::by_id` — never by name: two bindings never collide) and labels it `#cell@{name}@{binding}` — `body` is the active body's key, read off the `Inst` the walk is compiling (a `Free`/`Method` body: its declaration's node + the substitution's `types.key_of` keys; a `Lambda`/`AsyncBlock` body: its source node + the enclosing substitution's keys); the `for..of` loop variable binds before its cell mints (`loop.rs:319-339` → above `:404`, `promote_param`'s re-bind pattern) so the key is its binding's. `push_local` is never written; `Capture` is untouched here. |
| **2** (typed IR — Part A) | `LocalRef` in `typed/ir.rs`; `Recorder::bind` reads the `Local`. A reference to a local is recorded as its `LocalRef`. The old walk still compiles a lambda through `compile_lambda_fn`, where a capture is the body's own trailing parameter, so for keyed Phase 2 **a capture parameter is an ancestor binding under a local name**: `Local` gains `ancestor: Option<LocalRef>` and `Capture` carries `ancestor: LocalRef` — at the creation site the looked-up `Local` answers `{ up: 1, binding: l.binding }` when it is the parent's own, else its own `ancestor` with `up + 1` (a lambda nested in a lambda composes by the same rule) — and the lambda's Recorder records a reference to capture parameter `i` as `caps[i].ancestor`. The `Lambda` node records `captures: Vec<LocalRef>` — `caps` in the walk's order, over-captures included, so the shadow can equal the walk. Both die at the flip. |
| **2** (typed IR — Part B, the lowering) | `lower/frame.rs` and `lower/lambda.rs` per the contracts above — `BindingPlace`/`Frames` here; `CellLaw`/`law`/`captures` are Phase 3's (Part B's shadow takes the walk's verdicts: its keyed `CaptureCell` rows and the node's recorded list). A root body's IR tree lowers as one unit: at a `Lambda`/`AsyncBlock` node the lowerer takes the child's IR by its `Inst` and the node's capture list (the recorded one until the flip, `frame::captures(&child.ir)` after it), reserves the child's capture parameters, pushes a child frame and lowers the child there. A nested body's `FuncCode` and IR are filed under the child's `Inst` (the walk drains a lambda later than its parent, `pkg/body/closure.rs:115-130`; the fid is `Build::fid_of(&inst)`, `pkg/build.rs:249`); the shadow runs at the end of a `drain`, a nested body is compared inside its root's shadow and is never a shadow root. An initializer body (`FnKey::FieldInit` since Part I) lowers like any root: its own frame, a call at the literal. |
| **3** (the flip) | The walk types a `Lambda`/`AsyncBlock` node by pushing a child frame on the same compiler and recording its IR there; the list on the node is now derived (`frame::captures`), so E7's lambda loses its hidden parameter here. `Local.ancestor`, the node's recorded list and its child's `Inst`, the creation-site scan's capture use, `Capture`, `record_lambda`/`lambda_captures`/`record_lambda_sig`/`lambda_sig` (`pkg/sink.rs:249-268`, `pkg/build.rs:312-333`), `compile_lambda_fn`, `compile_async_block_fn`, the `FnKey::Lambda`/`FnKey::AsyncBlock` arms of `compile` (`body/compile.rs:41-63`) and the pre-pass walk family (`capture.rs:160-635`) are deleted with their last callers. The `async { }` block's two-pass answer inference stays a typecheck concern and runs under the child frame. `referenced_names`' one caller, `fstr.rs:102`, is re-expressed as an IR mention query (the IR references a `LocalRef`) in this step, and `capture.rs` is deleted with it — nothing of it survives the phase. |
| **4** (origins die) | Step 4 is the amended text: no splice, a callee with an interface-typed parameter keeps its `CallI`s; the planned `one_body` test is `a_callee_with_an_interface_parameter_keeps_its_indirect_calls`. |
| **5** (crossing) | `FnKey::FieldInit` becomes `BodyKey::Node { node: the field's declaration node, type_args: the struct's }`; its IR is a template over the struct's parameters; a literal's omitted field is a call, specialized at the site. `Types::place`'s `CaptureCell` arm and the K18/default decision 27/default decision 29 text as this table's flip row says; `place_body_local` is not written. `pkg/field_defaults.rs` is not written, `field_defaults::typecheck` is not a stage, and the `stage_tree`/`pkg_pipeline`/`public_face` gates do not list them. A nested body met again in the same compile reuses its `LocalBody` through `Build::body_of` (amendment decision 13). |

**Acceptance criteria (the amendment).** A reviewer can check all of these:

- The six tests of `crates/rut-driver/tests/scope_roots.rs` (named in Phases
  A1 and A3) pass; every result in `-p rut-driver` is unchanged.
- After Phase A1: `rg -n 'try_inline|Splice|splice_frame' crates/rut-compiler/src`
  is empty and no file `call/inline.rs` exists.
- After Phase A2: `rg -n 'Captures' crates/rut-compiler/src` is empty;
  `capsule_gate`'s `CAPSULES` has 13 rows and `FN_COMPILER_FIELDS` 9.
- After Phase A3: `rg -n 'see_as\(struct_subst' crates/rut-compiler/src/pkg/body/record.rs`
  is empty; every struct-code lane builds its own `FnCompiler`.
- After Part II: `rg -n 'BodyLocal|push_local|place_body_local|record_lambda|lambda_captures|referenced_names|pre_pass|D16|FieldDefaultIr|lower_inline|field_defaults' crates/rut-compiler/src`
  is empty.

## Goal

**The itch.** A package compile is not a function of its inputs. Today it
is a re-entrant walk over state the package does not own:

- it borrows the walk's ONE type table and ONE code sink
  (`pkg/pipeline.rs:49-63` — `types: &mut Types, program: &mut ProgramBuild`,
  and `Build::over(pkg, program)`), so every id it mints is a **program**
  id at the moment of its mint;
- when one of its bodies meets a dependency's generic, it **suspends
  itself**, takes the dependency's compiled node out of the graph — the
  node that parks the dependency's whole live name world — and compiles the
  dependency's body in between its own halves
  (`graph/emit.rs:144-157`, `:275-405`);
- so two compiles are alive at once, which is why the interner is a
  parameter of every door that interns (`pkg/state/mod.rs:262-263`), why
  `Build::lend_program` re-lends the sink (`pkg/build.rs:82-83`), why a
  `PkgScope` is parked on a graph node (`graph/program.rs:42-46`), and why
  nothing a package produces can be written down: its rows, its code and
  its export rows all carry positions in tables that exist only while the
  walk runs.

**The old law** is **the final-id law** — "an id is final at its mint, and a
key names its declaration. The program's tables are one set, owned by the
program compile; a package compile borrows them … nothing renumbers,
places, claims or unifies an id afterwards" (`an-id-is-final-at-its-mint.md:391-395`,
landed as `0ab879b3`). Every mechanism above is that law's natural output.

**The order.** The author has ordered the two-half shape: compile each package, then link:

1. from the manifests, the ProgramGraph; each package compiles **alone**, in
   topological order;
2. each package answers a `PkgCompiledData` — self-contained data, every id
   **local**;
3. a **Linker** renumbers, removes duplicates, and lays the one `Program`.

**Why this is not the Linker that died.** The link the final-id law removed
numbered packages *privately* — a `TypeId` was a `(scope, local)` pair with
12 bits of scope — and then had to make privately numbered, privately named
tables agree: rows carried and re-minted at every crossing door, a second
sameness vocabulary (`canon`, a ledger, `claim_is_total`), sameness decided
at the end, declarations keyed by spelling (the defect list is Ground
truth 19). This plan keeps none of that. **There is no private numbering**:
a key is a package's program-wide identity, stored once; a local id is only
an index into that package's table; the only numbering in the whole
compiler happens once, in the Linker, from keys. The final-id plan itself
named this as the shape a future scheme must take — "private rows plus one
deterministic renumbering" (`an-id-is-final-at-its-mint.md:1256-1257`).

**The new law in one line.** *A package compiles alone into compiled data —
local ids over keys — and the Linker alone mints program ids.*

---

## Current situation

### 0. Project / file tree structure

The tree below is the base (`04e3741d` plus Part I's A1–A3; the engine surface lives at `crates/rut-driver/builtin/`). Annotations name
the phase that changes a path: `(A1)`–`(A3)` are Part I, `(P1)`–`(P7)` are
the keyed phases (`P` for a phase; `K` names the laws), `(P5B)` is keyed Phase 5 Part B;
`✝` marks a file this plan deletes, `→` a rename/move, `(new)` a file this
plan creates. `…` stands for unchanged sibling files.

```text
rut.b2/
├── crates/
│   ├── rut-ast/                         # lexer + AST + grammar (one crate, three layers)
│   │   └── src/{lexer/**, ast/**, parser/**}
│   ├── rut-compiler/
│   │   ├── src/
│   │   │   ├── lib.rs
│   │   │   ├── dump.rs
│   │   │   ├── filed.rs                 # InPkg<T> dies (P5)
│   │   │   ├── host.rs
│   │   │   ├── identity.rs
│   │   │   ├── manifest.rs
│   │   │   ├── module_tree.rs           # (P7) re-keys rows by module_path
│   │   │   ├── mods/{mod.rs, edges.rs}
│   │   │   ├── session/{mod.rs, error.rs, files.rs, load.rs}
│   │   │   ├── graph/
│   │   │   │   ├── mod.rs
│   │   │   │   ├── program.rs           # ProgramGraph (P6)
│   │   │   │   ├── imports.rs           # ImportIndex
│   │   │   │   ├── inputs.rs            # CompileInputs/BoundDep
│   │   │   │   ├── walk.rs              # GraphWalk dies; compile_pkgs (P5)
│   │   │   │   └── emit.rs              # Emitter/TyEmitter die (P5)
│   │   │   ├── keyed/                   # (new P1)
│   │   │   │   ├── mod.rs
│   │   │   │   ├── key.rs               # NodeKey/TypeKey/IfaceKey/BodyKey/CaptureCell/BindingId (P1); member/bound/intrinsic vocabulary (P2); host/const/PlaceError vocabulary (P5)
│   │   │   │   ├── label.rs             # LabelNames/label (P5)
│   │   │   │   ├── data.rs              # PkgCompiledData (P5)
│   │   │   │   └── native.rs            # NativeTable/NativeEntry (P2)
│   │   │   ├── typed/                   # (new P2)
│   │   │   │   ├── mod.rs
│   │   │   │   └── ir.rs                # TypedIr/Kind/LocalRef/ParamBinding/BindingInfo
│   │   │   ├── link/                    # (new P5)
│   │   │   │   ├── mod.rs               # Linker
│   │   │   │   └── label.rs             # GraphLabels
│   │   │   └── pkg/
│   │   │       ├── mod.rs
│   │   │       ├── pipeline.rs          # the one schedule
│   │   │       ├── build.rs             # Build (absorbs ProgramBuild)
│   │   │       ├── sink.rs              # ProgramBuild dies (P5)
│   │   │       ├── bind.rs
│   │   │       ├── bodies.rs
│   │   │       ├── roots.rs
│   │   │       ├── exports.rs           # mint_rows/MintRows; read half -> data.rs
│   │   │       ├── data.rs              # (new P5) PkgCompiledData read half
│   │   │       ├── label.rs             # (new P5) CompileLabels
│   │   │       ├── typecheck.rs         # (new P5) typecheck::own
│   │   │       ├── templates.rs         # (new P5B) replaces generic_check
│   │   │       ├── generic_check.rs     # dies (P5B)
│   │   │       ├── mono.rs              # the dispatch tables (mono::drain dies P5B)
│   │   │       ├── state/ …               # mono.rs ✝ dies (P5: FnKey/Inst/InstKey)
│   │   │       ├── scope.rs
│   │   │       ├── scope/{decls.rs, foreigns.rs, labels.rs, names.rs}
│   │   │       ├── state/{mod.rs, keys.rs (new P1), types.rs, composing.rs, mono.rs, conformance.rs}
│   │   │       ├── resolve/{mod.rs, inst.rs, ty.rs, bounds.rs}
│   │   │       ├── declare/{mod.rs, collect.rs, gates.rs, members.rs}
│   │   │       ├── lower/              # (new P2/P3)
│   │   │       │   ├── mod.rs
│   │   │       │   ├── code.rs           # Code moves here from pkg/body (P3)
│   │   │       │   ├── place.rs           # PlaceCtx + the place_* helpers (P5)
│   │   │       │   ├── frame.rs        # Frames/law/captures
│   │   │       │   ├── expr.rs
│   │   │       │   ├── stmt.rs
│   │   │       │   ├── lambda.rs
│   │   │       │   ├── call/{mod.rs, free.rs, method.rs, intrinsic.rs, host.rs, iface.rs, fn_value.rs}
│   │   │       │   ├── async/{await.rs, block.rs, host.rs}
│   │   │       │   └── opt/…              # moves here from pkg/body with Code (P3)
│   │   │       └── body/
│   │   │           ├── mod.rs
│   │   │           ├── compile.rs
│   │   │           ├── fn_scope.rs
│   │   │           ├── capture.rs       # dies at the P3 flip
│   │   │           ├── recorder.rs      # (new P2)
│   │   │           ├── flow.rs
│   │   │           ├── tyenv.rs
│   │   │           ├── record.rs
│   │   │           ├── closure.rs
│   │   │           ├── intrinsic.rs
│   │   │           ├── intrinsic/{api.rs, launcher.rs}
│   │   │           ├── call/{mod.rs, free.rs, inherent.rs, path.rs, method.rs, …}
│   │   │           │   # inline.rs -> inherent.rs (A1); splice/try_inline die
│   │   │           └── asyncfn/{await.rs, block.rs, call.rs, host.rs}
│   │   └── tests/
│   │       ├── capsule_gate.rs
│   │       ├── body_home_gate.rs
│   │       ├── stage_tree_gate.rs
│   │       ├── public_face.rs
│   │       ├── pkg_pipeline_gate.rs
│   │       ├── parse_once_gate.rs
│   │       ├── word_gate.rs ✝          # dies (P2)
│   │       ├── keyed_keys.rs            # (new P1)
│   │       ├── typed_vocab.rs           # (new P2)
│   │       ├── typed_ir.rs              # (new P2)
│   │       ├── keyed_law.rs             # (new P5)
│   │       └── …
│   ├── rut-ir/
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── id.rs
│   │       ├── primitives.rs
│   │       ├── program/{mod.rs, code.rs, exports.rs, finish.rs, walk.rs}
│   │       ├── types/{boot.rs, crossing.rs, eq.rs, kind.rs, mod.rs, prim.rs, table.rs}
│   │       ├── ops/{mod.rs, nat.rs, op.rs, scalar.rs, table.rs}
│   │       └── sym/{mod.rs, well_known.rs}
│   ├── rut-vm/                         # heap ← engine ← host rings
│   │   └── src/{interp.rs, lib.rs, heap/**, engine/**, host/**}
│   ├── rut-driver/                     # CLI run/pack, compiler driver
│   │   ├── src/{run/**, builtin.rs, program.rs, pack/**, …}
│   │   └── tests/
│   │       ├── scope_roots.rs          # (new A1/A3)
│   │       ├── call_abi.rs             # inline_abi.rs -> call_abi.rs (A1)
│   │       ├── typed_ir.rs             # (new P2)
│   │       ├── keyed_link.rs           # (new P5)
│   │       ├── templates.rs            # (new P5B)
│   │       ├── one_body.rs             # (new P5)
│   │       └── …
│   ├── rut-lsp/                        # editor core
│   ├── rut-lsp-wasm/                   # wasm face
│   ├── rut-wasm/                       # playground/book engine
│   ├── rut-native/                     # source zip packer
│   ├── rut-fmt/                        # formatter
│   ├── rut-cli/                        # CLI
│   ├── rut-testkit/                    # Scratch test helper
│   └── rut-vm-threaded/                # threaded VM variant
├── pkgs/
│   └── <name>/
│       ├── host/                       # crate rut-<name>; build.rs packs ../rut
│       │   ├── Cargo.toml
│       │   └── build.rs
│       └── rut/                        # ordinary rut package
│           ├── rut.jsonc
│           └── src/…
│   # builtin (engine surface, beside rut-driver): crates/rut-driver/builtin/{rut.jsonc,
│   # src/{index.rut, async.rut, launcher.rut, future.rut, reflect.rut, codec.rut,
│   # disposal.rut, math.rut, primitives.rut, stacktrace.rut, ty.rut, weak.rut}}
├── docs/
│   └── src/reference/{compiler.md, compilation-model.md, structs.md,
│       embedding.md, async.md, …}
├── examples/
│   └── 05-todolist-web/src/mount.rs   # one ModuleSource literal
├── integrations/
│   ├── vscode-extension/
│   └── rut-highlightjs/
├── pkg-registry/                      # worker + web
├── demo/                              # playground
├── scripts/
└── benches/
```

`pkg/field_defaults.rs` is not written (P5): an initializer is a body of its
struct, `BodyKey::Node { node: the field's declaration node, type_args:
the struct's }`; `FieldRow` carries `key` (the field's declaration) and
`init: Option<NodeKey>` (the expression).

### 1. The walk owns one table and one sink

```rust
// graph/walk.rs:59-67
let GraphWalk { graph, diags } = walk;
let mut emitter = Emitter::new(graph, diags, table);
// the ONE table and the ONE sink — created once by the walk,
// lent to every package compile and every emission, moved onto
// the Program at the end (L1)
let mut types = Types::new();
let mut program = ProgramBuild::new();
emitter.compile_all(root, names, &mut types, &mut program);
emitter.finish(root, types, program)
```

`Types::new()` and `ProgramBuild::new()` have one production call site
each in this snippet — and `ProgramBuild::new()` has a second, the generic
check's private sink (`Build::scratch_program`, `pkg/build.rs:91-95`). `pipeline::compile` takes all three handles:

```rust
// pkg/pipeline.rs:49-63
pub(crate) fn compile<'a>(pkg: &'a Pkg, names: &mut Interner, inputs: CompileInputs,
    emit: &mut Emitter<'a>, types: &mut Types, program: &mut ProgramBuild) -> ProgramOutput<'a> {
    let mut pkg_scope = PkgScope::new(pkg, imports);
    let mut build = Build::over(pkg, program);
```

`Build` is a forwarder: its `program: &'r mut ProgramBuild` field
(`pkg/build.rs:51`) and every code-side door forwards to it
(`place`, `append`, `konst`, `reserve`, `fid_of`, `index_body` …,
`pkg/build.rs:196-317`).

### 2. The ask: a consumer re-enters its dependency

```rust
// graph/emit.rs:151-156
let Some((idx, mut node)) = self.graph.take_compiled(&inst.owner) else { return Err(()) };
let result = self.compile_body(names, types, build, inst, &mut node);
self.graph.store_compiled(idx, node);
result
```

`compile_body_inner` then builds the emission's own handle over the
**consumer's** sink (`Build::over(node.pkg, build.lend_program())`,
`graph/emit.rs:288`), runs the dependency's body in the dependency's parked
scope (`bodies::run(scope, names, self, types, &mut eb, roots)`, `:386`),
and appends the diagnostics to the **Emitter's** list (`:387-391`).

The sites that ask:

| ask | sites |
|---|---|
| a body | `pkg/body/call/foreign_generic.rs:205`, `call/foreign_struct.rs:373`, `call/trait_static.rs:452-453` and `:505`, `pkg/body/member.rs:79-82` (which turns `Err` into `u32::MAX` and records nothing), `pkg/mono.rs:260` |
| a type row | `pkg/resolve/inst.rs:216`, `:264`, through `TyEmitter::ask_ty` (`pkg/state/mod.rs:130-140`; `Future<T>` composes structurally — `pkg/state/types.rs:766-780`, no ask) |

`Emitter` is threaded as `emit: &mut Emitter` through every stage — the
survey counts 10 `use crate::graph::Emitter;` lines under `pkg/`, 26
`emit:` parameters outside `pkg/body/`, 24 inside it, and 28 `dyn TyEmitter`
parameters. `FnCompiler`'s sixth field is `emit` (pinned:
`capsule_gate.rs:300-313`).

### 3. Keys already exist — as AST handles over program ids

```rust
// filed.rs:52-58
pub(crate) struct InPkg<T> { pub(crate) pkg: Spec, pub(crate) at: InFile<T> }
// pkg/state/mono.rs:63-67
pub(crate) struct InstKey { pub(crate) decl: InPkg<AnyHandle>, pub(crate) args: Vec<TypeId>, pub(crate) origins: Vec<TypeId> }
```

`Types` keys its caches the same way — `type_inst: HashMap<(InPkg<AnyHandle>,
Vec<TypeId>), TypeId>` and `param_rows: HashMap<(InPkg<AnyHandle>, IdentId), TypeId>`
(`pkg/state/mod.rs:91`, `:97`). So the **declaration** half of every key is
already program-wide and data-shaped; the **argument** half is a list of
program `TypeId`s, which is what cannot leave the walk.

### 4. What a package publishes today

`ModuleExports` (`crates/rut-ir/src/program/exports.rs:244-271`, *survey*)
has seven vectors, and every row but the landed `ExportedNamespace`
carries **program** ids: `ExportedFn { fid:
u32, params: Vec<TypeId>, ret: TypeId, .. }`, `ExportedType { ty: TypeId,
impls: Vec<TypeId>, .. }`, `ExportedIface { iface_id: u32, args }`,
`ExportedMethod { fid, params, ret }`. **No code outside `rut-compiler` and
`rut-ir` reads `ModuleExports` or any `Exported*` row** (*survey*).

### 5. What the program carries

| id kind | carried by | walked by `unsettled_id`? |
|---|---|---|
| `TypeId` | 13 `Op` carriers (`Op::map_type_ids`, `program/walk.rs:121-195`), type rows, descriptors, `ConstVal::Type` (`program/code.rs:67`; `ConstValue::Type` in the plan), `FuncCode.{params,ret,regs}` | yes |
| fid | `Op::Call.func` (`ops/op.rs:283`), `Op::MakeClosure.func` (`:468`), `Op::MakeFuture.func` (`:482`), `Op::HostFuture.{poll,take,cancel}` (`:504`), `vtables[*][*]`, `disposal_impls[*]`, `offers.1` | **no** |
| const index | `Op::Const.k` | **no** |
| iface id | `TyKind::IfaceObj.iface_id` (`types/kind.rs:81-87`), `type_impls.1`, `iface_slots.0` | **no** |
| slot | `Op::CallI.slot` (`ops/op.rs:289-298`), `Op::MakeFutureI.slot` (`:490`), `iface_slots`, vtable fills | **no** |

(*survey*; `program/walk.rs:277-347` visits `TypeId`s only — no
`for_each_fid` exists in `rut-ir`.) The table's fixed prefix — its *boot* rows — is: `BOOT_LEN = 30`
(`types/table.rs:7`), `TypeTable::boot()` is the one constructor
(`types/boot.rs:51-58`), and `Types::new()` starts from it
(`pkg/state/mod.rs:196`). `FuncCode.spans` carries a **package-local**
`ModuleId` with no package key on `Program` (`program/code.rs:49-51`;
written at `pkg/body/code.rs:213-215`).

### 6. The generic body: compiled in the owner, at the moment it is met

The body compiler is fused typecheck + emit (`pkg/body/mod.rs:1-6`), so an
instantiation is produced by running it again over the owner's AST with a
concrete substitution. Beside it, the generic **check** already compiles
every exported generic body once against `#<param>` placeholder rows — into
a scratch `Build` that is then discarded (`pkg/generic_check.rs:147-257`;
`scratch_program` `:174-175`, `rollback` `:251`), and a placeholder receiver
gets a stub rather than a lowering (`pkg/mono.rs:104-111`). That code is
not a usable template: its op choices were made for the placeholder's
representation.

How many op choices read a type (on `31583f0e`, under `pkg/`):
`repr_of(` 34, `is_ref(` 15, `arith(` 14, `cmpop(` 8, `bitop(` 5,
`elem_of(` 5, `wrap_arith(` 2, `law_of(` 2, `eq_law_of(` 2; `TyKind::`
matches under `pkg/body` cover IfaceObj, Struct, Prim, Future, Opt, Enum,
Array, Map and Fn (the old AsyncFrame arm is gone under the parked-stack
law). Not every one is an emission site; §Measured M1 separates them into the twenty decisions a
lowering pass makes.

### 7. Data flow — today

```text
import sites → ProgramGraph::collect (Head verdicts) → gate
  → per node: resolve_imports → BoundDeps → pipeline::compile
       over the WALK's Types + ProgramBuild, with &mut Emitter
       a body meets a dep generic → Emitter::emit → the OWNER's parked scope
       → rows and code land in the one table / one sink
  → Emitter::finish → Program
```

---

## Expected behaviour

### The three representations

| representation | what it is | who makes it | who reads it |
|---|---|---|---|
| **typed IR** | a tree: every node typed, every reference a key expression, **no op** | the typecheck half of the body compiler | the lowering pass |
| **compiled data** | `PkgCompiledData`: `FuncCode` over local ids, keyed tables, export surfaces, templates, dispatch rows | the compile, then `pkg::data::snapshot` | the Linker; a consumer through `CompileInputs` |
| **the `Program`** | the VM's IR: every id a program id | the Linker | the VM |

A concrete body never needs the typed IR to outlive its compile: it is
typechecked, lowered at once, and stored as code. Only a generic body keeps
its typed IR, because its shape cannot be decided until the arguments are
known. The plan calls that retained typed IR a **template**; `PkgCompiledData`
is the **compiled data**, never "the record" (K15).

### The two halves

```text
Compiler::compile(root):
  (graph, manifest_diags) = ProgramGraph::of_manifests(root)  every deps row an edge; C2/C3 return to the gate
  gate(graph, manifest_diags)                    parse panels + manifest heads/cycles + file cycles (C1) + Phase-7 doubled spellings (I4)
  for node in graph, topological order:          dependencies first (already Compiled)
      graph.resolve_imports(node, table, manifest)  per node, reading own loaded trees + deps' compiled surfaces
      inputs = graph.inputs_of(node)             deps, closure, imports (built from that node's resolution)
      data = pkg::compile(node.pkg, inputs, names)
      graph.store_compiled(node, data)           the node becomes Compiled(data)
  Program = Linker::link(graph, root, labels)    the ONLY place a program id is minted
```

There is no session-wide object beside the graph: a compile's only view of
another package is the `CompileInputs` the graph hands it, and the Linker
reads the graph. `pkg::compile` is a function: source in, the dependency
data in, one `PkgCompiledData` out. It borrows no other package's scope,
AST, table or sink, and no second compile is ever alive.

`CompileInputs` has two data lists. `deps` is the manifest-declared set
(the compile's declared dependencies, used for declared-name binding and
capability gates). `closure` is the **reference closure**: the least fixpoint
seeded from `deps`, the owners of the node's resolved import leaves and the
prelude — for every package reached it adds the `pkg` of every key
occurrence in that package's compiled data — MINUS the direct `deps`
themselves (the base's `reached` minus direct deps, `graph/inputs.rs:511-518`;
`deps` is traversed for its keys but not listed), so every read door answers
from `deps ∪ closure`. It adds: `surfaces` (`ExportTarget`),
`decls` (every `DeclSpec`, `MemberSig`, `FieldRow`, `BoundRow`, `AliasTarget`,
`ConstValue`), the `types` rows' own keys (`TyKind`s embed local ids only),
`ifaces` (`IfaceDescKeys`), `consts` (`ConstValue::Type`), `host_rows`
(`params`/`ret`), `bodies` (their `BodyKey`s), `specializations` (their
`generic` and `type_args` keys), and `templates` IR (every `TypedIr` node/param/ret `TypeKey`,
every `CallTarget` variant, `MemberKey`, `BoundTarget`,
`ConstValue::Type`, `Member`'s receiver/type_args, and the nested
`Lambda`/`AsyncBlock` IR). It is computed
from already-compiled dependency data only — `inputs_of` runs before the
node's own compile, so a node's own placed keys never feed it. These are the
transitive owners a consumer needs even when it does not declare them (for
example `app` depending only on `mid`, while `mid`'s `Holder` has a field of
`base`'s `Pair`, or a `tasks` template calls `builtin`'s `sleep`). It is NOT the
whole manifest-transitive dependency set: a declared dep nobody references is
a node that compiles but is not in `closure` (its keys still feed the
fixpoint, the dep itself is not listed). The `PlaceCtx` read doors
(`decl`, `template`, `decl_facts`, `registration`, `body_key`) answer for a
foreign owner out of `deps ∪ closure`; declared-name binding uses `deps`
only; capability checks read the consumer manifest; data lookups use
`deps ∪ closure`. No package's data is reachable through any other door.

### Keys — a package's program-wide identity

> **Canonical types:** see §Contracts (the code fragment is defined there once).


**One source-node key.** `NodeKey { pkg, module, node }` is the one
program-wide identity of a **source node** — a declaration and a body-bearing
expression alike (a function, a method, a lambda, an `async { }` block, a
host row, a type declaration). `NodeId` is `{ kind: NodeKindId, idx: u32 }`,
the pair `AnyHandle` carries today (`crates/rut-ast/src/ast/handle.rs:199-202`);
one arena per kind, so an index alone collides. `NodeId`, `NodeKey` and every
key enum derive `Clone, PartialEq, Eq, Hash, Debug`. `InPkg<T>` dies;
`InFile<T>` stays. The module is a `ModuleId`, the owner's row index, not its
path — the author's decision, kept for performance: a key carries a `u32`
and compares as an integer; the path is stored once, in the owner's `modules`
row (K3). A dependency's `ModuleId` means nothing outside that dependency's
rows: every reference takes it from the dependency's own tree or data and
never computes it. `ModuleRef { pkg, module }` is the package-qualified
module reference used where a module without a declaration is named (an
export namespace target, an import target); two `ModuleId` numbers from
different packages are never compared without their `pkg`.

**`type_args` — the type arguments, as keys.** A declared type's or an
interface's are its own, in the order of its generic parameters. A body's
are the substitution it is compiled under, in the order of the generic that
owns it: a generic function's own arguments; for a method, the enclosing
struct's arguments **followed by** the method's own (`Box<i32>::get` has
`[i32]`; `Box2<i32>::same<str>` has `[i32, str]`); the enclosing generic's,
for a lambda or an `async { }` block inside a generic body
(`body/closure.rs:115-145`, `asyncfn/block.rs:167-174`); for a field initializer, the owning
struct's substituted `type_args` (the initializer is a body of its struct,
`BodyKey::Node { node: the field's declaration node, type_args: the
struct's }` — a lambda in it keys its own node); empty otherwise. Today's body index derives its list the same way
(`pkg/mono.rs:50-58`). Two consumers that specialize one template write the
same list — which is what makes their two bodies one key.

**`BodyKey::Node`** names a source node's body: a function, a method, a
lambda, an `async { }` block, a declared host row's thunk (the host function
itself), and a bodyless `intrinsic function` declaration in `builtin` (the
`reflect_*` rows, `crates/rut-driver/builtin/src/reflect.rut:10-37`). A lambda and a block
have no generics of their own; inside a generic body each is one body per
enclosing substitution (`pkg/state/mono.rs:9-22`).

**An async body is an ordinary body (the parked-stack law).** `async
function`, async methods, and `async { }` blocks type and lower as plain
functions (`BodyKey::Node { node, type_args }`): a call compiles the callee
normally, then emits `Op::MakeFuture { dst, func, argv_off, argc }` (or
`Op::MakeFutureI { dst, slot, argv_off, argc }` through an interface slot);
`await` emits `Op::Await { fut, dst }`, and the engine parks the running
task's call stack. There is NO start wrapper, weave frame/checkpoint, or
`AsyncStartWrapper` key; an exported async function's export row is its
body's own (`pkg/exports.rs`'s `MintRows`/export row, `asyncfn/call.rs`,
`asyncfn/await.rs`).

**`HostFamily` is the four thunks a `host async function` call mints, and
they are the called row's.** Every declared host row (plain or async) owns a
base host thunk `BodyKey::Node { node, type_args: [] }` that `host::lay` defines
directly from the collected `HostRow` (`FuncCode { name, host, params, ret,
regs: [], code: [] }`; no `host_sig` map survives). A call to a
`host async function` (`Linkage::Host`, `is_async`) lowers to `Op::Call` on
`__start` plus one `Op::HostFuture { dst, cell, poll, take, cancel }` — and it
follows the base in ignoring type arguments: a generic host async row's
`<args>` are neither checked nor forwarded (`pkg/body/call/foreign.rs:41-46`
returns before the type-parameter block, and `asyncfn/host.rs:140-143` builds
`__start` from `ef.params`, the declared value signature), so the type-param
law below is PLAIN host rows' alone; the four family thunks are
`BodyKey::HostFamily { of: called_row, family: HostAsyncPart::Start | .. }` with
parts `HostAsyncPart::{Start, Yield, Take, Cancel}` (no Wrap/EngineYield). Each is
a host-bound `FuncCode { name, host: Some(rendered), params, ret, regs:
params, code: [] }` (the base's family `regs: params.clone()`,
`asyncfn/host.rs:126`; a declared base thunk's and an `EngineNative` body's is
`regs: []`, `asyncfn/host.rs:36`) defined at `body_slot(key)`; lowering synthesizes
the four thunks and their
`HostRowRecord`s (`decl: called_row`, no `HostRow` metadata), and the
Linker folds equal keys. `HostFamily` carries no `type_args`: the family
thunk's params/ret are the call's declared signature shape (`__start` takes
the declared params -> opaque, `__yield` `(opaque)->i32`, `__take`
`(opaque)->ret`, `__cancel` `(opaque)->nil`). A declared bodyless
`intrinsic function` in `builtin`: `reflect_*` host-backed rows are
`BodyKey::Node` host thunks (lowering calls their host row, `CallTarget::Free
{ decl, type_args: [] }`); launcher rows (`crates/rut-driver/builtin/src/launcher.rut`,
package-private `export(pkg)`: launch/abort/sleep/race2/race_all/completer/resolve) and codec/panic rows are
`InlineLowered` free rows — launcher rows lower to `Op::CallNat`
(`pkg/body/intrinsic/launcher.rs`), codec/panic rows expand inline; they get
no HostRows entry/record and no BodyKey body, so no missing host binds at
boot. Only `StackTrace`/`Weak` member rows (`HostBacked`, owner `Some`) have
`BodyKey::EngineNative(NativeId)`, reached through `MemberKey.body` (set
from the member's `DeclSpec::Method.native`; a member has no `HostRowRecord`),
with a `NativeEntry { id, owner, name, host,
params, ret, shape, class }` entry in the compiler table, resolved by
`NativeTable::lookup(owner, name)` with the declaration's name ids (`IdentId`, well-known `sym::*` symbols);
the table has no package-declared side rows.

**The registration string is a rendering, never a key.** The string is
rendered from the `BodyKey` by `PlaceCtx::registration(key)` (the owner's data,
or the compiling package's own), onto
BOTH `FuncCode.name` and `FuncCode.host` for a host thunk (existing pins in
`crates/rut-driver/tests/async_host_fns.rs` read `fixture::probe__start`/
`__yield`/`__take`/`__cancel` from `func.name`); a normal compiled body is
named as today (`host: None`). The suffix table is fixed:
`HostAsyncPart::{Start,Yield,Take,Cancel}` → `__start`, `__yield`, `__take`,
`__cancel`; a declared
`builtin` intrinsic row renders `builtin::<row name>`; `EngineNative(id)` renders `builtin::{NativeEntry.host}` (it ignores the module segment — `builtin::capture_stacktrace`); a normal host row renders `pkg`, then the pure module-name segments of
`ModuleEdges::key_of(module_path)` split on `/` (empty root segment dropped;
`keyed/data.rs`/Linker hold only `ModuleRow.module_path` and no `ModuleTree`;
Phase 7 renames/factors these into pure `ModuleEdges::name_of(module_path)`
and `ModuleEdges::name_segments(module_path) -> Vec<&str>`), then the row name,
plus any family suffix. After pass 1's key assignment (one kept body per key) the Linker checks uniqueness over EVERY rendered host-bound registration string among the KEPT bodies (one site per kept `BodyKey`) — plain `BodyKey::Node` host thunks (e.g. `host function f`), `HostFamily` parts (a `host async function f` collides with a plain `host function f__start`, `f__yield`, `f__take`, or `f__cancel`), `EngineNative(NativeId)` and declared intrinsic host rows — and reports the L4 diagnostic (below) naming each site's `BodyKey`, declaring `NodeKey` and package label (not just `Spec`), returning `Err(vec![diag])` before `Program::finish`, instead of letting VM boot fail in `resolve_hosts` (which consumes each registration binding once via `take_binding`, `crates/rut-vm/src/host/boot.rs:136-166`). Two packages' equal-key `HostFamily` copies fold to one kept `BodyKey` before this scan, so the required one-family test stays one host-bound row and never trips L4. One `(of, family)` key renders one registration string and lays one host-bound `FuncCode`; `HostFamily` has no `type_args`, so distinct call type arguments never mint a second host-bound row. The
embedder's spelling (`pkg::net::connect`) does not move; `PkgCompiledData`
carries `host_rows: Vec<HostRowRecord>` (declared rows and synthesized host
family rows); the `PlaceCtx` read doors answer declaration facts, registration strings and templates for an own or a foreign owner through one door each.

**`GenericParam` rows stay.** A generic parameter's placeholder row is
`TypeKey::GenericParam(GenericParamKey { owner, param })`; the row stays in
`types` with its stable local index. Decision 15 of the old draft — delete
such a row from the compiled data — broke every later `LocalTy` index and every
template descriptor that named it. The rule now: a `TypeEntry` or
`IfaceEntry` whose key mentions a `GenericParam` is open
(`key.mentions_generic_param()` — no field stores it); the Linker never numbers it, a consumer never places it, and it is not
removed from the package table. `types` keeps `Vec` positions stable. The
linker counts only closed keys; a gate asserts every `LocalTy` in the data
indexes a live row.

**`Future<T>` is a structural row keyed by its element.** `TyKind::Future {
elem }` is a first-class shape (`TypeKey::Future(Box<TypeKey>)`), composed by
`TypeComposing::future(elem)` (`pkg/state/composing.rs:35,104-106`); `Future<T>`
is not a generic struct or interface descriptor. A generic trait's
declaration descriptor is an open `IfaceKey::Decl { decl, type_args:
[GenericParam(..)] }`; labels derive `Future<{elem}>` and the declaration
labels as today.

**Local and derived rows are keyed by what makes them equal, never by
`pkg`.** A capture cell a specialized shared body can reference is
`CaptureCell { body: BodyKey, binding: BindingId }`: `body` already carries
the source node and its substitution, and `binding` is the owner's recorded
bind ordinal, so two consumers lowering one body derive the same key and fold
to one program row. `respell_self` is `Derived { source, iface, concrete }`.
No key that a shared `BodyKey` can reach contains a package-local component;
`TypeEntry.label` is stored only where the key cannot derive it
(`CaptureCell`/`Derived`) and must be equal for equal keys. There is no
`Synthetic { pkg, ordinal }` variant, no `push_local`, and no per-body cell
counter; a cell is one `Types::intern_row(kind, key, Some(label))`.

**Canonical keys.** A key is canonical **by construction**: the key enums'
variants are the one spelling of each type, so there is nothing to normalize.
No canonicalizer exists — `TypeKey::canonical` and `IfaceKey::canonical` are
not written, and no door (`intern_row`/`push_row`/`place`/`reserve_key`/
`TypedIr::substitute`) rewrites a key at entry. The one dead spelling is
`Fixed(TY_OPT_*)` (an optional boot row is `Opt(Fixed(e))`); it is never
constructed; `Keys::record` checks it in debug builds (`debug_assert!`
over `OPT_ROWS` — the `Fixed(TY_OPT_` source grep is the release pin), so it
never reaches `Keys` and `Types::key_of` never answers it. `opt_row` is **placement**, not key canonicalization: `Types::place(Opt(Fixed(e)))` places `e`, then answers `opt_row(e)` when `e` is crossing, and lays a shape row otherwise. No `Opt(Fixed(e)) -> Fixed(opt_row(e))` rewrite exists.

**The fixed prefix.** Every type table starts with thirty rows that its one
constructor pre-seeds at ids 0..29 — the code's *boot* rows:
`TypeTable::boot()`, `crates/rut-ir/src/types/boot.rs:51-58`, `BOOT_LEN` at
`types/table.rs:7`. They belong to no package and to no declaration, so they
have no `NodeKey`. `Fixed(id)` is the key of a **non-optional** boot row —
the primitives, `str`, `bytes`, `opaque`, `nil`, `err`: the id itself, the
same in every package's table and in the program, because the VM compares
program type ids with these constants (K14, §Measured M7). An optional boot
row is keyed `Opt(Fixed(e))`, never `Fixed(TY_OPT_*)`. `Types::new()` seeds
`Keys` with two shapes: `Fixed(id) <-> id` for every non-optional boot row,
and `Opt(Fixed(e)) <-> opt_row(e)` for every `e in CROSSING_ELEMS`;
`key_of` is total for every row. Boot rows never enter through
`intern_row`/`push_row`. The plan keeps the name `Fixed` for the non-optional
boot rows.

**One body per key; the call site is the specialization site (K16).** A
non-generic source body has one `BodyKey::Node` body, compiled once whether
private or exported; a call through an interface-typed parameter is indirect
in it. An async function also has just this one `BodyKey::Node` body (the
parked-stack law: calls emit `MakeFuture` over its fid; no start wrapper). A
generic has one body per `type_args`. No body is spliced into another: a
call through an interface-typed parameter is indirect (`CallI`) in the
callee's one body, whatever the callee's size; per-call-site cloning is a
later optimization, not this plan's. It never produces a second body under a
split key. (Today a function
with an interface-typed parameter is compiled again per call site that
passes a concrete type — one body per list of "origins"
(`Inst.iface_origins`, `pkg/state/mono.rs:30-42`) — and a private one is
skipped as a root so that it is not compiled twice (`pkg/roots.rs:120-146`).
This plan drops the variants in Phase 4, so `BodyKey` has no origins.)

**Host families and intrinsic rows fold by key.** The parked-stack law has
no weave frames, checkpoints, engine-mint registry, or async-row table:
`async` bodies are ordinary bodies, `await` is one `Op::Await`, async calls
emit `Op::MakeFuture`/`MakeFutureI`, host async calls emit `Op::HostFuture`
over four host family thunks, and the launcher intrinsic rows
(`launch`/`abort`/`sleep`/`race2`/`race_all`/`completer`/`resolve`) lower to
`Op::CallNat` (`crates/rut-driver/builtin/src/launcher.rut`,
`pkg/body/intrinsic/launcher.rs`). The launcher rows are package-private
`export(pkg)` rows; `crates/rut-driver/builtin/src/async.rut` is the typed
async surface over them (`LaunchedFutureHandle`, `launch_future`, `sleep`,
`Either2`, `select2`, `select_all`, `Completer`, `completer`), re-exported
from `builtin`'s root. A calling package mints its own host-async
`HostFamily` thunks and intrinsic rows keyed by `BodyKey`; the Linker folds
equal keys back to one program row and one fid.

**`NodeKey` is the declaration half of every key.** `NodeKey` is the triple
`InPkg<T>` carries today (`filed.rs:52-58`); `BodyKey::Node` is `InstKey`
(`pkg/state/mono.rs:63-67`) with keys for ids. A type's key is its
declaration plus its `type_args`; a shape's key is the shape; a body's key
is its source node plus its `type_args`.

### Local ids — the data's references

A package's data stores every table entry once under its key and references
it by its **local id**; a key may also be spelled inline as a key
**expression** in a declaration, a type template, or typed IR. The tables
and their ids are:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


The compiled data's table wrappers use these newtypes; `TyKind` and `FuncCode`
inside the compiled data carry local table indices; `IfaceEntry.desc` is `IfaceDescKeys` (keys) until the Linker builds `IfaceDesc`; `TyKind` carries local ids by
contract (`snapshot` maps the compile's `TypeId`/`fid` to its table index
1:1; no program id appears in `PkgCompiledData` except the shared boot
prefix). Inside a package every comparison of local ids is a `u32` compare;
no local id is ever compared with another package's. Identity across
packages is decided by key, once per table entry, in the Linker. There is no
claim that the type system prevents a program `TypeId` from being spelled
inside a raw `FuncCode` field; the plan's gate tests that every index in a
package data is in its own table and the Linker converts at the boundary.

Every per-table key→local memo lives beside its table: `Types` uses `Keys`
(`by_id`/`by_key`, boot-seeded, written at the three row-creating doors
`intern_row`/`push_row`/`reserve_key`; `reserve_key` allocates the
placeholder row and records both `Keys` directions before children; `place_decl`/`place_*` patch only the reserved row via `row_mut`,
which changes no key), and the declaration,
interface and body row tables expose the same `intern`/`lookup` doors (keyed
by `NodeKey`, `IfaceKey`, `BodyKey`) so two import paths of one declaration
produce one row and one `LocalBody`. A key appears once per table; duplicate imports share its
local id. Typed declarations, field rows, `DeclSpec` signatures and typed IR
spell `TypeKey` expressions inline; K2's "stored once" applies to entries,
not to the occurrence of a key in a signature.

### The type row — a key and a kind

A laid type row is its **key**, its **kind**, and (only for a `CaptureCell`/`Derived` row)
its stored **label**:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


Take `Pair<i64, str>`:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


The data keeps the last line and the key says the first two —
`TypeKey::Decl { decl: Pair, type_args: [Fixed(8), Fixed(12)] }` is "the
generic named `Pair`, applied to `i64` and `str`", which is all a reader
needs to derive both the label and `inst`.

**The label law — one door, `label(key, stored, names)`.** A row's label
is derived from its key by one function in `keyed/label.rs`, with one
explicit context trait:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


Two implementations exist: `CompileLabels` (the compiling package's own
`PkgScope` + `CompileInputs` closure) and `GraphLabels` (the Linker's
compiled graph data). A `TypeEntry`'s label is
`label(&entry.key, entry.label.as_ref(), names)`, so a `CaptureCell`/`Derived` row uses
its stored label and every other row derives; a `GenericParam` row finds
its spelling in the owner declaration's `generics: Vec<Name>` (no reverse
interner read); an own-package `Decl` finds its `DeclEntry` in the compiling
package's own names; a dependency's `Decl`, the shape children and the
`Future`/`IfaceObj` children recurse through the same context.

| key | `label.id` | `label.text` |
|---|---|---|
| `Fixed(id)` | a non-optional boot row's | a non-optional boot row's |
| `Opt(child)` | `?{}` over the child's label | `?i32` for `Opt(Fixed(TY_I32))`; a boot optional row has no stored label |
| `Decl { decl, type_args }` | the declaration's (`DeclEntry.name.id`) | the declaration's name, then `<a, b>` when `type_args` is not empty |
| `GenericParam { owner, param }` | the parameter's | `#<name>` from the owner declaration's `generics` |
| a shape (`Array`, `Map`, `Tuple`, `Fn`, `Future`) | the family's well-known symbol | today's spelling over the children's labels — `Array<{}>`, `map<{}, {}>`, `({})`, `function(..) -> (String, String)`, `Future<{}>` |
| `IfaceObj(iface)` | `sym::IFACE_OBJ` | `[interface] <iface label>` (exact pinned `Name::new(sym::IFACE_OBJ, ...)`) |
| `CaptureCell { body, .. }` / `Derived { source, .. }` | stored on the row (source's label for `Derived`) | stored on the row |
| `Member { receiver, .. }` (before placement) | — | the receiver's label (`label(receiver)`, the base's placeholder label) |

The exceptions are only the local/derived rows: a capture cell is keyed
`CaptureCell { body, binding }` and labelled `#cell@x@{binding}`. Every other
reader of
a name calls the one door: the Linker, for each program row it lays, and
`Types::place`, for each row it lays into a compile's table. Today seven
sites render a crossable row's label — `pkg/state/composing.rs:111`,
`:125`, `:145`, `:158`, `:185`, `:196-214` and `pkg/resolve/inst.rs:386-393`
— and they move into `keyed/label.rs`.

The program's rows keep a label on every row because the VM reads them:
fifteen sites read a row's label through `Program::type_name` — fourteen
spell a trap or a host-boundary message (`host/ret.rs:86`, `:450`,
`host/convert.rs:106`, `engine/threaded/object.rs:417`, …), one is the
reflect door (§Ground truth 27). The names that are identity for the VM
are three and do not move (K14).

**Provenance is the key — `RutType.inst` dies.** `inst` was the
compiler's way of asking "which generic, which arguments" before a key
existed. Every reader now asks `Types::key_of`:

| reads `inst` today | asks instead |
|---|---|
| `pkg/state/conformance.rs:107-113` — the base's name id, to find the generic's impl rows | `key.decl`, then its `DeclEntry.name.id` |
| `pkg/state/types.rs:147`, `:300`, `:346` — walk `inst.args` | walk `key.type_args` |
| `pkg/state/types.rs:1692-1696` — `Future<T>`'s `T` | `TypeKey::Future`'s element key (`TyKind::Future { elem }`) |
| `pkg/resolve/inst.rs:654-680` — substitute a row's arguments | substitute the key |
| `pkg/body/call/trait_static.rs:390-398`, `:404-408` — `respell_self` copies the fields, the name and `inst` | the respelled row is a `Derived` row (below) |
| `crates/rut-ir/src/program/walk.rs:104-109` — the id walk visits `inst` | the arm is deleted |
| `crates/rut-ir/src/types/table.rs:103-110` — `intern` scans `(name.id, inst, kind)` | reuse is `Keys.by_key` |
| the writers, `pkg/resolve/inst.rs:327-333` and `:394-401` | name the key at the door |

No reader after the link exists: the VM reads no `inst`, and
`Program::finish` reads neither a name nor an `inst`.

**The site that makes a row names its key.** Without `inst` a row cannot
say which instantiation it is, so the two doors where a row enters take it:
`Types::intern_row(kind, key, label)` and `Types::push_row(kind, key, label)` (14 callers — 12 `intern_row`, 2 `push_row`; Phase 1 moves the capture-cell site to `intern_row(kind, key, Some(label))`, leaving `push_row` one caller, and every site keeps `Some(rendered)` until Phase 5 derives the label — `None` from then on, `Some` only on `CaptureCell`/`Derived`; §Measured M15); `row_mut` patches a kind and changes no key. Reuse is by
key, which is also what keeps two specializations apart when a parameter
their fields do not mention differs — `Phantom<i64>` and `Phantom<str>` —
where `(name.id, kind)` could not. `Types::new()` seeds `Keys` with the boot
rows; a capture cell is interned by its own body's lowering as
`CaptureCell { body, binding }` through `Types::intern_row(kind, key,
Some(label))` (no `push_local`, no per-body counter).

`respell_self` (`pkg/body/call/trait_static.rs:338-416`) is the one
row-making site that is no declaration's: for a devirtualized call (D10) it
rewrites a struct's fields under `Self := concrete` and today hands the
result its source's `name` and `inst` — a second row with the first one's
name and `inst`, told apart only by its `kind`. It is `Derived { source,
iface, concrete }`, a view derived from three keys, storing its source's label,
and memoized on `(key_of(source), iface, key_of(concrete))`.

### The compiled data

> The contract block in §Contracts is canonical; this section explains the
> compiled data's fields and the data rules that fill them. The old draft called
> this value "the record"; the vocabulary law calls it the **compiled data**
> (`PkgCompiledData`) and leaves *record* to the language's struct/record
> literal.

> **Canonical types:** see §Contracts (the code fragment is defined there once).


- **The export surface is its own table.** `ModuleExports` and the
  `Exported*` rows die (K17); their successor is not `decls` alone but
  `surfaces: Vec<ModuleSurface>`. A module's surface is the list of names
  the module exports — its own exported declarations, its re-export rows,
  its `export * as ns` namespace rows, and their edge visibility and
  capability gate:

  > **Canonical types:** see §Contracts (the code fragment is defined there once).


  A re-export row carries its source name (no alias: the base binds no `as` —
  it looks the alias up as the imported name and refuses the import, §Contracts)
  and targets the declaration's `NodeKey` in the declaring module. An
  `export * as ns from "./a/b"` row targets a `ModuleRef`; the consumer
  walks the target module's surface in the owning package's data. An
  `export(pkg) { f } from "./child"` edge carries the edge's `vis` on the
  row (the declaration's own visibility may be wider); a capability-gated
  export carries `gated` on the row (the current rows carry
  `gated: Option<&'static str>`, `crates/rut-ir/src/program/exports.rs:57`,
  `:109`, `:230`, `:279`). `decls` is own declarations only; a foreign
  declaration is named by its `NodeKey` in the surface or in the import
  index, never copied into the consumer's `decls`.

- **Every declaration kind has a row.** The canonical `DeclEntry`/`DeclSpec` shape is in §Contracts: per-parameter `requires: Vec<BoundRow>` (`BoundTarget::{Iface,Type,Union}`), `Method { owner, takes_self, vis: FieldVis, ... }` (receiver is `params[0]` when `takes_self`; interface methods inherit interface visibility), `Const { ty, value }` (a const's crossability is derived from this row, never stored), `Alias { target: AliasTarget }` (non-generic; `Union` aliases are bound-only and never cross), `Enum`/`Interface` carry no `linkage`/`requires`; `gated` is stored on `DeclEntry` (the source) and copied to `ExportRow.gated` for the export edge (derived into `DeclFacts.gated`); `type_impls` lives only in `DispatchRows`.

- **Methods live in `decls` as rows and in their owner's ordered list.**
  A struct's and an interface's `methods: Vec<NodeKey>` preserve vtable
  slot order; each method's `DeclSpec::Method` row carries its signature,
  visibility, marker (`[disposal]`), generics and owner. An inherent
  method's body key is `BodyKey::Node { node: method_key, type_args:
  receiver_args ++ method_args }` (computed by `PlaceCtx::member`, not stored; `DeclSpec::Method.native`
  only overrides StackTrace/Weak members to `EngineNative(id)`); an interface method has no body key.
  `MemberSig` no longer carries `body: Option<BodyKey>` (an interface method
  has no body; an inherent method's body is derived from its key).

- **A body entry carries its key.** `BodyEntry { key: BodyKey, code:
  Option<FuncCode> }`: `Some(code)` is a body this package compiled (its
  `FuncCode` uses local ids), `None` is a reference to a body another
  package compiled. `BodyEntry::key()` is total; the old
  `Defined(FuncCode)` had no key though `number_bodies` called
  `entry.key()` (laid at `snapshot`). `Specialization { generic:
  NodeKey, type_args: Vec<TypeKey>, body: LocalBody }` records what this
  package specialized (renamed from the old `Instantiation` to avoid the
  dying `graph::emit::Instantiation`). `body_slot(key)` on `Build` reserves
  a `LocalBody` on first ask, so a self-recursive call resolves; local body
  order is the reservation order — each root at its ask, a specialization at
  its first ask inside the body being lowered, a closed-union enumeration at
  its stage — and the Linker's
  program function order is topological package order × that local order,
  duplicates skipped (default decision 3).

- **Templates are the generic-template closure, not only exports.**
  `Template { decl: NodeKey, name: Name, params: Vec<GenericParamKey>, ir: TypedIr }`;
  `decl` is a node key (a declaration has no local id; methods are rows too). The
  `templates` list holds **the closure of K6's four root sets** — every
  exported generic function; every public bodied method of every declared
  struct (exported or not) whose owner or method is generic; every struct's
  initializer bodies; and every generic an own body root may specialize —
  with every private generic helper reachable from any of them recorded here
  too, so a consumer can specialize `helper<U>` after substituting the outer
  `T`. (A generic's
  template is typed IR against its parameter rows, `pkg/generic_check.rs:147-257`
  generalized; no body is emitted by the owner for a generic.) Decision 8 is
  revised accordingly: a private generic has no separately emitted body,
  but its template is in its owner's closure; a generic called only inside
  its own package is still specialized by its owner's compile (its
  template is recorded — K6's own-body root set). A closed-union exported generic keeps its
  enumeration (`enumerate_closed_unions`, now reading the package's
  decls/templates rather than `ModuleExports`).

- **Interface descriptors are keyed, not owner-local ids.** `IfaceEntry {
  key: IfaceKey, desc: IfaceDescKeys }` (open derived: `key.mentions_generic_param()`) where `IfaceDescKeys {
  base: IfaceBase, args: Vec<TypeKey>, generics: usize, methods: Vec<IfaceMethodKeys> }`
  and `IfaceMethodKeys { name: Name, takes_self: bool, is_async: bool,
  params: Vec<TypeKey>, ret: TypeKey }`.
  an open `IfaceKey::Decl { decl, type_args }` for a generic trait names its
  descriptor (`IFACE_DECL_BASE`, `pkg/state/mod.rs:51`); `TypeKey::IfaceObj(IfaceKey)`
  names an interface object's type row; `Future<T>` is `TypeKey::Future(Box<TypeKey>)`
  (`TyKind::Future { elem }`), not an interface descriptor. `Types::place` lays both the object row and
  its local descriptor through `place_iface` (below), mapping every key
  through `place`.

- **Dispatch rows are defined, not a placeholder.**
  `DispatchRows` collects the VM-facing tables by local id and key:
  `vtables` (`(LocalTy, LocalIface, Vec<(LocalSlot, LocalBody)>)`),
  `disposals` (`(LocalTy, LocalBody)`), and `type_impls` (`Vec<(LocalTy,
  LocalIface)>`) — the parked-stack law has no async-row or yield-slot table
  (`Program` fields at `crates/rut-ir/src/program/mod.rs:15-50`). The Linker
  maps each local id through the package's numbering, dedups by key (`(final
  type, final iface, slot)` for a vtable fill; first writer wins and a
  conflicting filler is rejected by key equality (no diagnostic row)), orders
  by final package/type/iface order, and materializes `vtables` and
  `disposal_impls` with default `None` rows for all final types.

- **Host rows are keyed rows.** `HostRowRecord { key: BodyKey, decl: NodeKey,
  params: Vec<TypeKey>, ret: TypeKey, type_params: usize }` (`params` the WIRE
  signature, `DeclFacts.params` the value signature; `is_async` is not stored on
  the record);
  `host_rows` holds one record per declared free row (a plain host row, a
  host async row and a `reflect_*` intrinsic declaration — all keyed `Node`,
  a generic host row included) and one per synthesized host-family part,
  including nested-module rows. An InlineLowered launcher/codec row never
  enters `HostRows`, and neither does a `StackTrace`/`Weak` member: it is not
  a host row (no `HostRow` can be built for it — `row_of` takes a
  `Linkage::Host` free `FnNode`, `host.rs:193-283`), it has no record, and
  its `EngineNative` body is the first calling compile's, synthesized at the
  reference. `decl` is the declaring/called `NodeKey` for every record (a
  family part's `of` row). The declared-entry rule is ONE shape: every
  `HostRowEntry` is a declared free row and its `fid` is the base thunk
  `host::lay` defines (key `Node { node: decl, type_args: [] }`). A generic
  host row is legal, as in the base: each type parameter crosses as its
  linked type id — one `u32` per parameter prepended to the wire row
  (`host.rs:234-250`); the call validates the count and emits one
  `Op::Const { TypeId }` per parameter ahead of the value arguments
  (`call/foreign.rs:78-129`); only a `T` spelled in the VALUE signature is the
  crossing refusal (`host.rs:143-149`), and a generic host row used as a VALUE
  refuses "is generic" (`host_rows.rs:199-224`). Two same-named lists are two
  things: `HostRowRecord.params` is the thunk's WIRE signature —
  `Fixed(TY_U32)` per type parameter, then the value parameters — while
  `DeclFacts.params` is the declaration's VALUE signature (what the call's
  arity check counts and the export row carries, `exports.rs:268-270`). `mint_rows` lays no export
  row for an unexported row (a `reflect_*` row). Every row `host::lay`
  returns is recorded there. The embedder's table and the Linker read these
  records; `registration` renders a row's string from its key; no
  `host_sigs` map survives beside them.

- **Type entries keep the open rows.** `TypeEntry { key, kind, label }`
  keeps every row the compiler laid, including open (`GenericParam`/
  template) rows — a row is open iff `key.mentions_generic_param()`; an open
  row is one a template (or the template typecheck) laid for an instantiation
  like `Holder<T>` or `[T]`, never the base's generic template row (laid
  through Phase 4 keyed `Decl(decl, [])`; Phase 5 stops laying it) — with
  stable `LocalTy` positions. Open rows are not
  numbered by the Linker; a `place` call never places an open key except
  inside the owner's template substitution. No row is deleted from the
  `Vec`; no index shifts. (The old draft's default decision 15 removed
  the row and shifted every later local id while leaving descriptors
  dangling.)

- **Read doors on the compiled data.** `decl(&NodeKey) -> Option<&DeclEntry>`,
  `type_entry(&TypeKey) -> Option<&TypeEntry>`, `iface(&IfaceKey) ->
  Option<&IfaceEntry>`, `template(&NodeKey) -> Option<&Template>`,
  `body(&BodyKey) -> Option<LocalBody>`, `surface(ModuleId) -> &[ExportRow]`,
  `module_path(ModuleId) -> &str`, `body_key_of(&NodeKey) -> BodyKey`
  and `registration(&BodyKey) ->
  Option<Box<str>>`. `place`, `member`, `label`, the binder and the Linker use these
  doors; `relay` is not a separate mechanism — `place` reads the owner's
  entry or declaration template directly.
### The typed IR

The body compiler's walk is fused typecheck + emit (`pkg/body/mod.rs:1-6`).
It is split in two halves that share one intermediate:

```text
typecheck half (the walk, emission removed) ──▶ typed IR ──▶ lowering half ──▶ code over local tables
```

**Rules of the typed IR:**

- **T1 — typed, keyed, op-free.** Every node carries its type as a `TypeKey`
  expression and every reference as a key or a resolved target. No node
  holds an `Op`, a register or a label. The owner's `FuncCode` is the only
  form that carries local ids.
- **T2 — keyed from birth.** A node's type is recorded as a key the moment
  inference fixes it (through `Keys`). The same text serves an own body, a
  template and a specialization.
- **T3 — open exactly where `T` matters.** The typed IR records everything
  typecheck resolved and leaves open only the decisions of §Measured M1 that
  depend on a parameter's identity or kind — no more. A receiver whose kind
  is already known (`[T]`, `Map<K, V>`, `Future<T>`) is decided and recorded
  even when its element mentions `T`: `[T].len()` is a `Builtin` op, not open. A
  bare `T`, or an interface object whose concrete type is `T`, stays open. An
  open member or field access has no type the walk can fix, so its result
  type — and the type every binding that reads it carries — is the
  projection key `TypeKey::Member { receiver, name, access }`, never a
  guessed one: `Types::place` resolves it on the placed receiver (a method's
  `MemberKey.sig.ret`, a field's `FieldRow.ty` at the receiver's args), so a
  template types `let y = x.foo(); y.len()` with `y: Member { receiver: T,
  name: foo, Method { [] } }` and every use stays right after substitution.
  A `Call`/`Method` node also records what the owner
  knew about the target (free/member/intrinsic/host/async), so lowering does
  not re-resolve a target from source.
- **T4 — one reader makes code of it.** Lowering is a function of (typed
  IR, the package's `CompileInputs`, the own `PkgScope`, the type table in
  hand, and the members by key) and writes into the code sink in hand. It
  never reads an AST node. Every callee is an `Op::Call` to a body: a
  same-package non-generic callee's (lowered once from its own recorded typed
  IR — the call site holds its `LocalBody` by key, never its IR), a generic
  callee's specialization, a foreign callee's row. No body reads another's
  IR; `Build::body_ir` is read by `bodies::run` (each root lowers from its
  own) and by the template-closure scan — never for another body's IR.

**The inventory** — one node per form the walk dispatches on (the 25
`ExprRef` and 11 `StmtRef` variants, §Measured M14):

| form | the node carries | decided at lowering |
|---|---|---|
| `Lit` | the literal's value and suffix; the type when the context fixes it | D6 the register type and bits |
| `Path` | which kind: a local binding, a module const (its key and value), an enum member (the enum's key, the index), a function (its body key) | D7 a `ConstValue::Type`; D8 a fn value's closure |
| `Call`, `Method` | the receiver, the member name, the arguments, the receiver's type; the target as resolved — a free fn's `NodeKey`, a concrete member's `MemberKey`, an intrinsic `NativeId`, an interface and method under a bound, or **open** only when the member lookup/dispatch decision is parameter-dependent (a bare `T`, an interface object whose concrete type is `T`, or a `TypeKey::Member` projection — whose concrete receiver is known only after substitution) — never merely because the receiver's type mentions a parameter — plus the static target facts (`is_async`, host kind, linkage) and the call-site origin list `origins: Vec<TypeKey>` (the walk's pre-read `iface_origins` row, `call/free.rs:255-301`; empty on ordinary calls; deleted in Phase 4 with `Inst.iface_origins`); its `ty` is a `TypeKey::Member` when open (T3) | D8 the target, D9 the dispatch form, D10 devirtualization, D5 an intrinsic expansion |
| `Field` | the receiver, the name; the index when the receiver's type is concrete; its `ty` is a `TypeKey::Member` when open (T3) | D2 the repr; the index when open |
| `Index` | the receiver, the index | D9 the family, D3 |
| `Unary`, `Binary` | the operator, the operands, their types and the result type | D5 the family, D4 the `==` law, D11 |
| `Assign` | the place (a binding, a field chain, an index, a map entry), the value, the compound operator | D1, D2, D3, D5, D11 |
| `Cast` | the operand, both types | D5 `Conv` |
| `Tuple`, `Record`, `ArrayLit`, `ArrayRepeat`, map literal | the elements; the result type | D7 the `ty` operand |
| `FStr` | the parts | D11 |
| `Lambda` | source `node: NodeKey`, its own typed IR, its parameter types; until the flip `captures: Vec<LocalRef>` (the walk's list), after it the ancestor `LocalRef`s derived from the IR | D13 promotion, D8 its body key, D7 the cells |
| `Block`, `If`, `WhenExpr` | Block `stmts` + `tail: Option<IrNode>`; If/WhenExpr arms; result type | D14 the merge move, D12 a fold |
| `When` | the scrutinee, the arms, the patterns | D4, D12 |
| `Await`, `AsyncBlock` | the operand; the block's own typed IR; its captures are its ancestor `LocalRef`s; the cold `MakeFuture`/`HostFuture` shape | D18 the async op/call shape |
| `Typeid` | the type | D7 `ConstValue::Type` |
| `Let`, `Return`, `Break`, `Continue`, `Expr` | Let carries `bindings: Vec<(BindingId, TypeKey)>` (destructuring tuples included); value | D1, D13 |
| `While`, `ForOf`, `ForC` | parts; ForOf carries its loop variables as bindings `Vec<(BindingId, TypeKey)>` — a plain header's variable too, not only a destructured header's (`law(ir, takes_self)`'s own loop rule reads it) | D15 the loop family, D13 |
| `Self` | — | the receiver binding (`self`) |
| `Error` | — | never lowered |
| `Assert` | the operand and its type | the nil-checking field read / `NilDeref` trap (one `GetF`, not "never lowered" — see §Measured M1's Assert row; today `pkg/body/expr.rs:171-182` lowers `postfix e!` that way) |

`Error` is the only never-lowered form; `Self` lowers to the receiver binding. `Assert` was wrongly
listed with them in the old draft; `postfix e!` is legal source and lowers to
a nil check (`pkg/body/expr.rs:171-182`: one deref read on the operand's
optional row, trapping `NilDeref` on nil). It has its own inventory row.

### Lowering — the pass that decides code shape

Lowering makes the eighteen per-body decisions of §Measured M1 (D1–D18
without D16, and D20's type-dependent verdicts) for one body with concrete types. D19
(releases) is derived later by `Program::finish`; D20's re-run verdicts are
made by lowering (or by the typecheck/template pass where the owner can
decide them) — never by the Linker. Lowering is the emission half of today's
walk, re-homed: each `lower_*` function owns one inventory row and holds the
code that today sits at the M1 sites. It uses the body compiler's
(`FnCompiler`'s) existing capsules — `Code` and a register-and-cell
allocation for bindings — which move from `FnCompiler` to `Lowerer` in Phase
3 (the flip, after the walk has stopped emitting), and ends in
today's `Code::finish`, so the optimizer runs where it runs now.

Lowering has exactly **two triggers**, both inside a compile:

1. a package's **own body**, right after its typecheck;
2. a **specialization**, right after substitution.

Never the Linker. Async bodies and host-family thunks lower through the same
two triggers (a `host async function` call synthesizes its four family
bodies where the call is lowered; an async call just emits `MakeFuture` over
the callee's ordinary `BodyKey::Node` body).

**The lowering's doors.** Deciding a call on a concrete receiver needs that
type's members, and lowering needs the own package's names:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


`MemberKey { owner: NodeKey, member: NodeKey, receiver: TypeKey, type_args:
Vec<TypeKey>, sig: MemberSig, body: Option<BodyKey> }`; an own type answers
from `scope`'s member doors (`find_inherent_member`, `builtin_impl`,
`pkg/resolve/bounds.rs:41`, `pkg/scope/foreigns.rs:244`); a placed type
answers from its owner's `decls`/`methods` through the row's key. A method
answer uses `receiver_args ++ method_args` for `type_args` (§Keys). This is
the only name question that survives typecheck, because its answer depends
on `T`.

**The lowering target.** A typed-IR `Call`/`Method` whose receiver is
concrete may name a function (plain or async), a declared host row, an
intrinsic free/launcher row, or a host async function. Lowering resolves
these from the node's recorded target plus
`PlaceCtx::decl_facts(&NodeKey)`:

- a call to a function (plain or async, own/imported/private, generic
  specialization included) targets its `BodyKey::Node { node: decl, type_args }`;
  a plain call emits `Op::Call`; an async call emits `Op::MakeFuture { dst,
  func, argv_off, argc }` (or `Op::MakeFutureI { dst, slot, argv_off, argc }`
  through an interface slot) over that already-lowered body fid — no start
  wrapper and no separate async body;
- a call to a `host async function` (`Linkage::Host`, `is_async=true`)
  synthesizes the four host family thunks `HostFamily { of: decl, family:
  HostAsyncPart::Start | .. }` (registration suffixes `__start`,
  `__yield`, `__take`, `__cancel`), defines their host-bound `FuncCode`s at
  `body_slot(key)` (`name` and `host` rendered), and emits `Op::Call` on
  `__start` followed by `Op::HostFuture { dst, cell, poll: __yield, take:
  __take, cancel: __cancel }`; the call's value is `Future<ret>`; a generic
  host async row's type arguments are ignored, as in the base
  (`call/foreign.rs:41-46`) — `__start` and the family records take the value
  signature (`type_params: 0`);
- a call to a plain host row reads `DeclFacts::linkage/type_params` and
  targets its base thunk through `Build::body_slot(&ctx.body_key(decl))` —
  `BodyKey::Node { node: decl, type_args: [] }`, own or foreign: the owner's
  thunk is an ordinary body, a consumer's slot is `BodyEntry { code: None }`,
  and the Linker folds the two; a
  generic PLAIN host row gets its type-id arguments prepended (the base's
  host-row type-param law, kept — `call/foreign.rs:78-129`); the registration
  string is rendered onto both the thunk's `FuncCode.name` and
  `FuncCode.host`;
- an intrinsic target lowers through the intrinsic table
  (`pkg/body/intrinsic/`): a launcher free row (`launch`/`abort`/`sleep`/
  `race2`/`race_all`/`completer`/`resolve`, `InlineLowered`) emits one
  `Op::CallNat`; a codec/panic free row (`InlineLowered`) expands inline;
  a `StackTrace`/`Weak` member (`HostBacked`, owner `Some`) targets
  `MemberKey.body = Some(EngineNative(id))`; a `reflect_*` host-backed local
  intrinsic free row is `CallTarget::Free` to its `BodyKey::Node` host thunk;
- an open target is resolved after substitution through the same facts.

`DeclFacts { is_async: bool, linkage: Linkage, type_params: usize, params, ret, gated, marker }` (host is `linkage == Linkage::Host`) is a read of
the owner's data, never a copied row; `PlaceCtx::decl_facts` answers it for an own
or a foreign declaration. K9 below records the resulting crossing law.

### Templates — how a generic's body crosses

**A generic is a declaration; a template is compiled data.** The plan keeps
the words apart:

| word | what it is | where it lives |
|---|---|---|
| **generic** | a declaration with type parameters — `first<T>`, `struct Pair<A, B>`, a generic method | the source; `decls`, under a `NodeKey`, with its parameters and bounds |
| **type template** | a generic struct's fields laid over its parameters — field types as key expressions with `GenericParam` leaves (today's "template row", `pkg/declare/collect.rs:648`) | `DeclEntry::Struct { fields }` (and `Enum`/`Interface` analogously) |
| **template** | the body of a generic function or method, typechecked once, as typed IR | `Template { decl: NodeKey, name: Name, params: Vec<GenericParamKey>, ir: TypedIr }`, in `templates` |
| **instantiation** | a concrete type or body made from a template | a type by `place`; a body by substitution and lowering — a body instantiation is always called a *specialization* and listed in `specializations` |
| **to specialize** | to make a body from a template: substitute the generic parameters, then lower | the consumer's compile (or the owner's compile for its own call sites) |

What has no separate emitted body: a generic struct (it has a type template),
a private generic helper (its template is in the owner's closure; no eager
code is emitted), a closed-union exported generic (enumerated concretely by
its owner), and a declaration without a body. Below, *the template* always
means the third row; *the typed IR* is `Template.ir`.

**The template closure.** `typecheck::own` runs before `templates::typecheck`; the latter seeds roots from K6's four sets: every exported generic
template; every public BODIED method of EVERY declared struct, exported or
not, whose owner or method is generic (the base's `roots::templates`
iterates every struct, `pkg/roots.rs:234-242` — a private generic
implementor's vtable fill is a body the ask at `build_vtables` must find, in
its own package and in a consumer that places the type an exported template
constructs); every struct's initializer bodies (each typechecked there, as a
template over its struct's parameters); and every generic template an own
body/root may specialize. Private unexported/uninstantiated generic declarations keep latent diagnostics until exported or instantiated. It is the transitive closure of those roots: if `lib` exports `wrap<T>` whose body calls a
private `helper<U>(x: T, y: U)`, `helper`'s template is in `lib.templates`
too. Otherwise a consumer specializing `wrap<i32>` could meet
`BodyKey::Node { node: helper, type_args: [i32, U] }` and have no template
to lower it from, while K10 forbids reading `lib`'s source. The owner's
`templates::typecheck` records the closure; a generic that is only ever
called inside its own package still has its template in the closure and its
owner's compile specializes it as today. EVERY struct's field initializer
is a template root of `templates::typecheck` — none is a `typecheck::own`
root: its body is `BodyKey::Node { node: the field's declaration node,
type_args: the struct's }`, a template over the struct's `GenericParamKey`s
(typechecked there, over the struct's parameter rows); `snapshot` ships
K6's root set and its closure. The scan reads every root's IR — own
bodies from `Build::body_ir_entries()`, initializer bodies from the
templates made here — for EVERY generic call target
(`CallTarget::Free`/`Method`/`Open` whose callee is a generic declaration or a method of a generic struct — its owner or method generic —
whether its type arguments are concrete like `helper<i32>` or
`GenericParam`s) recursively through nested `Lambda`/`AsyncBlock` IR. It also
follows record construction/initializer IR transitively: when an
initializer constructs an owner-private struct whose own initializer calls a
generic helper, that nested initializer is itself a root and pulls its
helper's template. Thus a consumer calling an omitted field's initializer can
reach an owner-private generic helper (e.g. `export struct Style { public id:
function(i32)->i32 = function(x: i32)->i32 { return helper<i32>(x); }; }`
with private `helper<U>` ships `helper`'s `Template` in the owner's data); a private struct's
initializer reached only through an exported template's `Record` node ships by
the same rule — the closure decides what ships, nothing else. Every
`TypeKey::Decl { decl, .. }` occurrence the scan reads (own body IR,
template IR, exported declaration types) also follows `decl`'s OWN `impls`
(the owner-relative rule's list for the owner's own scan — a declared fill's
body is asked for by `build_vtables`, `public(pkg)` methods included, and the
same templates serve a consumer lowering the owner's templates; a consumer's
own placement reads only `crossable_impls`) to the implementing methods'
templates; a non-`public` generic method no mentioned type uses stays latent. The scan
visits each template once (a visited set keyed by the declaration's
`NodeKey`), so mutually recursive generics (`f → g → f`) end.

**A template is the generic's body typechecked once, against its own
parameter rows, and recorded as typed IR.**

Typecheck never needs the concrete `T`: a bare `T` has no methods and a
bound is admission-only, so the walk resolves every name and fixes every
type as a key expression with `GenericParam` leaves. Its open rows
(`Holder<T>`, `[T]`, `?T`) are laid through `Types::intern_row` and
`TypeComposing` directly — `Types::place` refuses any key that mentions a
`GenericParam` with `OpenKey`, so template typecheck never calls it. Nothing is stubbed,
because nothing is emitted: the stubs today's generic check mints are
artifacts of emitting against placeholders (§Measured M1).

A consumer (or the owner for its own call site) that meets a specialization
does two things, both in its own compile:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


`substitute` matches each `TypeKey::GenericParam(GenericParamKey { owner,
param })` leaf by the whole pair, not by a bare `IdentId`, so a struct's `<T>` and
a method's `<T>` (`Box2<T>::same<T>`) do not collapse. `Template.params` is
`Vec<GenericParamKey>` from the declaration's parameter list in order; its
labels find the parameter `Name` in the owner declaration's `generics`.

**Same-key recursion.** `templates::specialize` checks
`find_specialization(&tpl.decl, type_args)` first; a
miss reserves `Build::body_slot(key)` and calls
`record_specialization(Specialization { generic, type_args, body })` before
lowering, so a generic body calling itself at the same `type_args` returns
its own reserved `LocalBody` instead of tripping the cycle guard (a lowering
failure calls `Build::undo_specialization(&tpl.decl, type_args)`; the reserved
slot stays an unreferenced `BodyEntry { code: None }` because the pipeline
stops before snapshot).

**The cycle guard.** `Build`/`specialize` holds an in-progress stack keyed
by the active declaration's `NodeKey` (a capsule that dies with the compile),
shared as `Rc<RefCell<Vec<NodeKey>>>`; `Build::enter_cycle(decl, owner, diag)
-> TcResult<CycleGuard>` pushes `decl` and returns an RAII `CycleGuard` whose
`Drop` pops the declaration (`pub(crate) struct CycleGuard
{ stack: Rc<RefCell<Vec<NodeKey>>>, decl: NodeKey }`). Because all fields are
copied/cloned out of `tpl` before the call, `specialize(ctx, tpl, ..)` never
holds a borrow of `ctx.build` while calling `ctx.build.enter_cycle`; the
refusal's `diag` is born by the one door `ctx.diag(at, "generic instantiation
cycle: `{name}` instantiates itself")` (the existing text, `pkg/mono.rs:34`,
`graph/emit.rs:167`; the template's resolved `name` supplies `{name}`), so no
caller derives a module name. A duplicate active declaration is refused by
`enter_cycle` itself: it pushes `OwnedDiag { pkg: owner, diag }` and returns
`Err(())` without pushing the declaration. A same-key recursive
specialization is NOT a cycle — a generic function or method calling itself,
a field initializer constructing its own struct (the nested spelling, through
another initializer, or through a function) — because
`specialize` checks `find_specialization(&tpl.decl, type_args)` before
`enter_cycle`, and on a miss (after entering the guard) reserves
`body_slot(key)` and records the `Specialization` BEFORE lowering, so the
recursive call returns that reserved `LocalBody`; only a different-`type_args`
recursion on the active declaration is refused — one diagnostic per root
that meets it, from Phase 5 Part B on (with `enter_cycle`'s closing-ask
guard; `bodies::run`'s continue-on-failure loop from Phase 4 step 1 lets each
root that meets it report once). Through Phase 4 the old per-frame guard
stands and `f<T> → g<[T]> → f<[T]>` reports twice, as the base does; the
base's guard also differs in keying by declaration alone, so it refuses the
same-key recursion this plan answers with the reserved slot — a deliberate
delta of Phase 5 Part B. Run-time recursion is the
program's own: today the bare nested spelling does not parse, the
parenthesized one trips the body compiler's `expression nesting too deep`
guard (`pkg/body/flow.rs:99`), and a recursion through a function hangs —
Part I's A3 makes the nested spelling the ordinary recursive call it is, and
the plan keeps run-time recursion legal. Because the guard owns a
clone of the `Rc`, a failing lowering can return through `?` while
`bodies::run` continues compiling later bodies without leaving a phantom
active declaration that would cause false cycle diagnostics. A key already
recorded in `specializations` is memoized and returns its `LocalBody` instead
of re-entering. The owner's `typecheck` emits nothing and does not recurse,
so it does not catch this; the stack does.

**A template's diagnostics belong to the owner.** A diagnostic that depends
on `T` is raised while lowering the specialization in the consumer, but its
span is an owner `ModuleFileSpan` and its text is rendered against the
owner's label and source. Every compile diagnostic is born as an
`OwnedDiag { pkg, diag }`: `pkg` is the compiling `Spec` for an own-package
error and the template's owner `Spec` for a template error; `PlaceCtx::diag`
births the `diag` with the owner's module NAME key (`a/b` — the raw key
`PkgFiles::key` spells today, never the module path `a/b/index.rut`, which
`render_diags` could not look up), reading the own package's module tree or
the owner's `ModuleRow` inside that one door (never from the consumer's
`PkgFiles`; Phase 7 names the derivation `name_of`/`name_segments`).
`compile_pkgs` labels each `OwnedDiag` with `DiagLabels` at the boundary;
`Build::err` takes an explicit site/provenance instead of assuming
`self.files` is the owner. A `FuncCode.spans`/`pos` on a specialized body is
filled from the template's owner-resolved `pos`; `Code::finish` does not
call the consumer's `files` to resolve a foreign template span. (Decision 6
of the old draft — "`FuncCode.spans` and `pos` are unchanged" — is amended
accordingly.)

The template reads only the template and the declarations the template
names. It reads no source and no AST. The decisions that depend on `T` are
made here, with `T` known.

### The crossing doors

> **Canonical types:** see §Contracts (the code fragment is defined there once).


K9 has **two crossing operations and five read doors**:

1. `Types::place` — every type row and interface descriptor a dependency
   contributes; `place_iface` is its descriptor half called from `place` for
   `TypeKey::IfaceObj` and directly for `impls`/`type_impls`. Typecheck and
   lowering call it the moment a foreign key must become a `TypeId` of the
   table in hand — a call target's parameter and return keys, a member
   lookup's receiver — so every key in a lowered call is a local row.
2. `PlaceCtx::member` — a concrete type's member (signature, body key, type
   args); lowering asks it directly.
3. The five `PlaceCtx` read doors — `decl`, `template`, `decl_facts`,
   `registration`, `body_key` — one door per question, each branching inside
   on `key.pkg == ctx.pkg`; they copy no row and add no second placement
   path, and no `own_*` or `CompileInputs` twin of them exists.

`place` reserves and records `key -> TypeId` **before** placing children (a placeholder kind patched by `row_mut`); `place_iface` reserves its local iface id and memo key before mapping method keys. A recursive struct (`?Self`), a self-receiving interface and a finite mutual shape (`F<T> { g: G<T> }`, `G<T> { f: ?F<str> }`) therefore terminate — the memo answers the second visit. An infinitely growing instantiation (`N<T> { k: [N<[T]>] }`) overflows the stack in the base and is out of scope here (a depth limit is a later plan's); `PlaceError` has no `Cycle`. Rollback never removes a row: `unreserve_key`/`unreserve_iface` drop only the key-table entry and leave the reserved row/descriptor at its stable index (reserved, unshipped — `open` is a key's predicate, not a flag), so no later `LocalTy`/`LocalIface` shifts. The match is exhaustive and does not ask the owner's `types` for a row that may not exist:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


`place_decl` lays a declared type key in ONE way: it substitutes the owner's
declaration (`DeclSpec::Struct`/`Enum`/`Interface` with its method rows,
own or foreign, read through `ctx.decl`) at `type_args` — the fields'
`TypeKey` expressions and the `Enum`/`Interface` signatures — applies
`Linkage::Intrinsic`'s hidden field and intrinsic mark
(`pkg/resolve/inst.rs:454-456`), lays the `impls`/`requires` keys, and
interns the result under the same key. It never looks for a row in the
owner's `types` (whether the owner happened to instantiate the key changes
nothing) and no owner-local id crosses. Initializers are never placed: an
initializer is a body of its struct, called by a literal that omits the
field; crossing is a body row and a template in the closure, nothing else
(the old `record_literals` cross-package-default refusal pin is updated to
the carried behavior, and a foreign literal that omits a field with NO
initializer is refused with today's plain missing-field text — the
cross-package-defaults wording retires; the structs book page notes it). A template that
mentions a `GenericParam` is only substituted in the owner's or consumer's
context with concrete arguments; a template's key expression is never placed
open. The owner is the key's `pkg`, found in `deps ∪ closure` (never by
scanning tables for a row); a key owned by the compiling package itself
resolves through its own scope.

`place_iface` is memoized by `IfaceKey`: for `IfaceKey::Decl { decl,
type_args }` it substitutes the owner's `DeclSpec::Interface` (`base`,
declared `args`) and each method row's `DeclSpec::Method` signature at
`type_args` — the same one substitution `place_decl` uses — placing every
resulting key (the applied `type_args` included, so `IfaceDescKeys.args`
name rows the Linker can map); `TypeKey::Future(elem)` composes `TypeComposing::future(elem)` over the placed elem,
and a generic trait's declaration descriptor is the open `IfaceKey::Decl` row.
`type_impls` resolves a foreign `IfaceKey` to the local iface id via
`place_iface`. `place` is memoized by key through `Keys`; `Keys` is the
two-way memo (`by_id`/`by_key`) seeded with the boot rows in
`Types::new()`. It is written at the three row-creating doors,
`intern_row(kind, key, label)`, `push_row(kind, key, label)`, and
`reserve_key(key)` (allocate placeholder row, record both directions before
placing children); `row_mut` patches a reserved kind and changes no key. A capture cell is interned as `CaptureCell { body,
binding }` by its own body's lowering; no `push_local` door and no per-body
counter exist.

> **Canonical types:** see §Contracts (the code fragment is defined there once).


**What crosses for a declared type (M4).** The owner's `DeclEntry` carries:
fields as `TypeKey` expressions with `GenericParam` keys (name, visibility,
const flag); parameters in order (`generics: Vec<Name>`); `linkage` and
`gated`; `impls` and the visibility-filtered `crossable_impls` as `IfaceKey`
expressions; `requires: Vec<BoundRow>`; the method rows' signatures
(`DeclSpec::Method` + `methods: Vec<NodeKey>`). **The owner-relative
crossing rule.** `place_decl` lays a declaration's `impls` iff the placed
declaration's package equals `ctx.owner` — the compiling package for an own
body, the template's owner while a specialization lowers — and
`crossable_impls` otherwise; the `DispatchRows.type_impls` pairs and the
fills come from that chosen list. So a consumer's own use of an exported
type never gains a `public(pkg)` conformance (`impl_exports.rs:61-79`,
`package_local_impl_does_not_cross`), while a consumer lowering the owner's
`make<T>` sees the owner's `impls` — the conversion and fill the template
body expects, whose templates the owner's declared-fill edge ships. The consumer's `place`
substitutes the type template and the checks that today's
`scratch_foreign_inst` path skips (`inst.rs:224-236`, §Measured M4) now run
on the placed concrete type; the intrinsic hidden field and map-key checks
run where they belong (in the owner's typecheck or in the consumer's
`place`, never skipped because the owner's `admit = false` run did not
mark).

### The Linker — the only minter

> **Canonical types:** see §Contracts (the code fragment is defined there once).


`link` takes the graph, the root `Spec` and the `DiagLabels` built from
the `PackageTable` (label rendering needs the session's uniqueness rule,
`session/mod.rs:211-218`; `Linker` itself reads no `Pkg`/`Doc`/`Ast`).

1. **Assign ids to every closed key, then lay rows.** Pass 1, in
   topological package order × each package's local table order:
   - types: a non-open `TypeEntry` whose key is unseen takes the next
     program `TypeId` (a non-optional boot `Fixed(id)` maps to itself; an
     optional boot row's `Opt(Fixed(e))` maps to `opt_row(e)`); a key seen again
     maps to the row taken;
   - interfaces: the same assignment by `IfaceKey` (non-open only);
   - consts: assign program const indices by key;
   - bodies: `bodies` assigns fids by `BodyKey`; a `code: Some(_)` body whose
     key is unclaimed takes the next fid; a duplicate or a `code: None` entry
     maps to the claimed fid. A `code: None` entry whose key no package
     claimed is the L1 diagnostic. **This is the duplication removal.** This pass fills
     the existing per-package `Numbering`; it never replaces it with a fresh
     one (`number_bodies` in the old draft overwrote the `Numbering` that
     the type/iface/const passes had filled).
   Pass 2, still in topological order, builds rows once per key from the
   first package that showed it, using both complete local→program maps:
   - a type row's `kind` maps every embedded local type id and `iface_id`
     (`TyKind::map_ids`; `IfaceObj` needs the iface map assigned in pass 1);
   - a row's label is `label(&row.key, row.label.as_ref(), &graph_labels)`
     (K18);
   - interface descriptors are built from `IfaceDescKeys` by mapping every
     argument/method key through the assigned maps (the Linker maps every key in `IfaceDescKeys` through its key→program-type map).
2. **Slots.** Final interface order is the UNIQUE final `iface` rows in
   program-id order (pass 1's first-assignment order over all packages in
   topological order; duplicate `IfaceKey`s skipped exactly as pass 1 maps
   them to one row); a final slot is the running sum of those final
   interfaces' method counts in that order (the same `iface_slot` rule as
   today, `pkg/state/types.rs:1465-1476`, now over the unique final order —
   interfaces two packages both use are counted once). `Types::iface_slot` enumerates ONLY non-open local `IfaceEntry` rows (open
   `IfaceEntry`s get no local slot ordinal and contribute no method count, so
   closed slot ordinals match final slots). For each package,
   `Numbering.slots` is indexed by local slot OFFSET — the offsets lowering
   baked into `Op::CallI.slot`/`Op::MakeFutureI.slot` and vtable fills — and
   sized to the package's slot count (the sum of its non-open interfaces'
   method counts): the non-open local interfaces are enumerated in local
   order, and each one's whole method range maps as a range — local start
   offset `L` with final start slot `F` maps `L + k` to `F + k` for every
   `k < method_count` (each ordinal is `start + method index`).
   Packages with different local iface orders therefore map independently.
3. **Bodies.** For each kept body (first `code: Some(_)` per key in topological
   order), renumber in place: `params`, `ret`, `regs`, then every op's type
   operands, call targets, slots and const indices. `Op::map_type_ids` and
   `Op::map_refs` are in-place/mutable APIs; `Ref` has the three carriers
   `Fn(&mut u32)` — `Call.func`, `MakeClosure.func`, `MakeFuture.func`,
   `HostFuture.{poll,take,cancel}` — `Slot(&mut u32)` — `CallI.slot`,
   `MakeFutureI.slot` — and `Const(&mut u32)`, and a closure writes through
   the operand it is handed; the carrier list is the one §Current situation 5
   spells and `unsettled_ref` walks.
4. **Assemble** `Program`: built rows, descriptors, `iface_slots` built as
   `Vec<(u32, u32)>` — for each unique final iface row in final unique iface
   order, for each method index in order push `(final iface id, method index)`;
   the pair's position is the final slot (`Program::slot_of` and the L2
   declared-fill check read this table; never left empty), the sorted union of
   `type_impls`, dispatch tables from `DispatchRows` (mapped, deduped by
   key, first-writer wins, no diagnostic, deterministic order),
   consts (each kept `PoolConst` maps `ConstValue::Type(key)` through the
   type map to `ConstVal::TypeId`, `Float(bits)` to `F64(f64::from_bits(bits))`, `Int(v)` to `I64`,
   `Bool(b)` to `Bool`, `Str` to `String`; indices in topological
   package/local first-seen order (no `Ord` on `ConstKey`)), funcs, offers. Every per-type `Program` table gets a row for every final
   type — `vtables` and `disposal_impls` with `None` where no fill exists (the
   VM indexes directly and panics on a hole). `Program.name` is
   `labels.package_label(root).to_owned()`.
5. **Prove, then finish.** Every reference resolves; every declared pair
   fills every slot; `unsettled_ref`; `Program::finish()`.

The program's function order is packages in topological order, each
package's bodies in local order, duplicates skipped. Same source ⇒ the same
`Program`.

**Corrected fragments.** The old `number_bodies` made a fresh
`Numbering::default()` and overwrote the map entry; the passes now share
one `Numbering`. The old `renumber` called `self.slot` inside a free
function claiming a `Ref::Slot { iface, method }` while `Op::CallI` has only
`slot: u32`, and used `map_type_ids` returning an `Op` while discarding it.
The contracts below pin the new shapes:

> **Canonical types:** see §Contracts (the code fragment is defined there once).


`Numbering.types` is indexed by the package's local row index and carries
the program `TypeId` for a closed row (open rows have no program id; no
closed body refers to them); `map_type_ids` takes the local `TypeId` as the
panic-free in-range index only after the assert in the gate. `map_refs` and
`map_type_ids` are in-place `&mut self` / `FnMut` APIs beside each other in
`rut-ir` (contracts).

**The proof grows to every reference.** `Program::unsettled_id` becomes
`unsettled_ref`: its walk gains fid, slot, interface id and const index
beside `TypeId` (§Measured M7). The Linker is the one minter of all five
kinds, so one proof covers all five.

### The graphs

**The module graph is a DAG, and a module is its file (K11).** An import
cycle between files is refused by the landed law: `ModuleEdges::resolve_graph`
reports a back edge as `SpecEdge::Cycle` (`mods/edges.rs:129`) and the
recording door refuses it (G7, `:392`); this plan changes nothing there. The
tree's rows are keyed by the module path (Phase 7):
`ModuleTreeBuilder::add_row(&mut self, module_path: &str) -> ModuleId`
answers a file's row and records the doubled spelling; a specifier's stem
reaches a row by probing its two spellings through `ModuleEdges::probes`
(`ModuleTree::row_of_stem` calls the one probe law, never re-spells it). A
doubled spelling (`x.rut` beside `x/index.rut`) is refused by the specifier
(the landed law) and becomes a load/gate diagnostic naming both module paths
when staged input carries both (the compiler load does not `assert!` on user
input; the editor still reports the list from `doubled()`).

**The ProgramGraph is the manifests'.** `ProgramGraph::of_manifests` takes the
root set and returns `(graph, Vec<Diag>)` — C2 (unresolvable manifest row) and
C3 (package cycle) diagnostics ride beside the graph and are reported by the
one gate alongside C1/I4/parse panels; it never short-circuits before the gate: from each root, every `deps` row (and the root's `dev-deps`) is an
edge to the package that answers that name; recursion is cycle-guarded; the
prelude is every node's virtual dependency when `prelude_spec != spec`
(never the prelude's own dependency). A dependency nobody imports is still
a node: it compiles, its exported bodies and its declared host rows ship (the rows demand their boot bindings like an imported dep's), and its diagnostics surface.
`check_program` collects every loaded package as a root (a roots slice), not
only the entry root; `compile_pkgs` passes the root. The task order is the
manifest topological order.

**Import resolution is a per-node stage.** `resolve_imports` runs for a node
after all of that node's dependencies have compiled and before the node
itself compiles. It builds the node's `ImportIndex` from the node's own
loaded declaration/module trees and each dependency's compiled `surfaces`
(dependencies compile first in topological order): every import leaf
resolves to `ImportTarget::Own { target, decl: Option<NodeId>, alias }`,
`ImportTarget::OwnNamespace { target, alias }` or `ImportTarget::Dep { pkg, graph_node,
module, decl: Option<NodeId>, namespace, alias }` (graph_node is always the node of the owning
`pkg`; a namespace leaf keeps the named dep's root, while a named re-export leaf stores the
surface row's target pkg/graph_node/module/decl). The owner is identified by the
graph node and the module row is compared only inside that owner's data (or
as the whole `NodeKey` `{ pkg, module, node }`), never by comparing bare
`ModuleId` numbers across packages. Strings are resolved once in the graph;
no reader turns a module path into a row. The pre-compile gate reads
manifests and loaded declaration trees only: it collects every parsed/staged
package's parse panel, every unresolved manifest head (C2) and every
package/file cycle (C1/C3); Phase 7's rekeyed tree adds the doubled module
spelling (I4) at the same gate.
Import-leaf verdicts are split: the pre-compile gate reports C1/C2/C3/I4 only;
`resolve_imports` reports I1 (unresolved head/leaf) and I3 (cyclic re-export)
and the unexported/wrong-visibility I2 rows (G1/G2/G5 from
`graph/walk.rs:239-333`, `:537-553`); a capability-gated I2 refusal happens in
`bind::deps` from compiled data. A file import cycle is C1 (the landed G7
law); `resolve_imports` never emits G4 or a file-cycle refusal. Nothing
compiles while the gate or the node's leaf list has a diagnostic. The
diagnostics table below carries the rows.
The import index and `CompileInputs.deps` are produced from that same
per-node resolution; `closure` is then the least fixpoint §Expected behaviour
defines (the graph's `bound_dep_origins` walk, `graph/emit.rs:428-461`, now
walking every key occurrence in the reached packages' compiled data —
`surfaces`, `decls`, `types`, `ifaces`, `consts`, `host_rows`, `dispatch`,
`bodies`/`specializations` (its `generic`/`type_args` keys) and `templates` IR (with every `ConstKey::Module(NodeKey)`) — rather than
`ModuleExports`). `graph/inputs.rs` computes it
in Phase 5 from already-compiled data only.

**`CompileInputs` is the reference closure.** `deps` is the manifest-declared
direct set; `closure` is the closure; `imports` is the resolved index.
`BoundDep` keeps the base's node index and origin under their new names
(`graph_node: usize` — the import leaves match it — and `pkg: Spec`) and
`kind: DepKind` beside the data reference:
`BoundDep { graph_node, pkg, kind, data: &PkgCompiledData }`. (The old draft
dropped `closure`, `graph_node` and `pkg`, which broke every transitive owner
and every re-export leaf.) Declared-name binding searches `deps` only;
capability checks read the consumer manifest; the `PlaceCtx` read doors
answer a foreign owner out of `deps ∪ closure`.
This is still a compile's only view of another package; K1 and K12 are
updated together.
### Walkthrough — the example from source to program

This section is the design as an implementer meets it. The structures are
this plan's contracts; the function bodies illustrate them.

#### The program

```rut
// greet/src/index.rut          rut.jsonc: { "name": "greet" }
export struct Vec2 { public x: f64, public y: f64 }

export function len(v: Vec2) -> f64 {
    return (v.x * v.x + v.y * v.y).sqrt();
}

export function first<T>(xs: [T], fallback: T) -> T {
    if (xs.len() == 0) { return fallback; }
    return xs[0];
}

function shout(msg: str) -> str { return f"{msg}!"; }   // private to greet
```

```rut
// app/src/index.rut
import { Vec2, first, len, shout } from "greet";

offer function main() {
    let v = Vec2 { x: 3.0, y: 4.0 };
    let n = first([10, 20], -1);
    let d = len(v);
    let s = shout("x");             // refused: the import leaf names an unexported declaration (I2)
}
```

```jsonc
// app/rut.jsonc
{ "name": "app", "deps": { "greet": { "path": "../greet" } } }
```

| in the example | what it exercises |
|---|---|
| `Vec2` | a declared type that crosses packages, and `place` |
| `len` | an ordinary exported function: compiled once, referenced from `app` |
| `first<T>` | a template, a specialization, a `specializations` record |
| `shout` | a private body: compiled, never exported; its import leaf is the I2 diagnostic (unimported, `shout(..)` would be an unknown name at typecheck) |
| `main` | an `offer function` |

#### Three names for one thing

| identity | what it is | who sees it |
|---|---|---|
| **key** | the thing's program-wide identity | stored once per table; compared only by the Linker |
| **local id** | the key's index in one package's table | the compiler, while compiling that package |
| **program id** | the number the VM sees | minted once, by the Linker |

`Vec2` is one key. It might be local `t30` in `greet`'s table and `t31` in
`app`'s; neither is the program's `TypeId(41)`.

#### Step 1 — the whole compile

> **Contract:** the implementation fragment is in §Contracts.


#### Step 2 — the package graph, from the manifests

> **Contract:** the implementation fragment is in §Contracts.


```text
node 0  builtin   (the prelude; collected as a node, never its own dep)
node 1  greet     deps: builtin
node 2  app       deps: builtin, greet
```

#### Step 3 — the gate and import resolution

`resolve_imports` runs **per node, after all of its dependencies have compiled and before that node compiles**: it reads the node's own loaded declaration/module trees and each dependency's compiled `surfaces` (dependencies compile first in topological order) and answers every leaf as `ImportTarget::Own { target, decl: Option<NodeId>, alias }`, `ImportTarget::OwnNamespace { target, alias }` or `ImportTarget::Dep { pkg, graph_node, module, decl: Option<NodeId>, namespace, alias }` (graph_node is always the node of `pkg`, the owning package; a namespace leaf targets the named dep's root, a resolved named re-export leaf stores the surface row's target owner/module/decl). The pre-compile gate reads manifests and loaded declaration trees only: it reports every parsed/staged package's parse errors, every unresolved manifest head (C2) and every package/file cycle (C3/C1); Phase 7's rekeyed tree adds the doubled module spelling (I4). Import-leaf verdicts: the pre-compile gate reports C1/C2/C3/I4 only; `resolve_imports` reports I1, I3 and the unexported/wrong-visibility I2 rows; capability-gated I2 refusals happen in bind::deps from compiled data; compiled surfaces are never read at gate time. Nothing compiles while the gate or the node's leaf list has a diagnostic. A cyclic re-export is an I3; a file import cycle is C1; a package named both `x.rut` and `x/index.rut` is I4 that names both module paths, not a panic.

#### Step 4 — one package's compile

> **Contract:** the implementation fragment is in §Contracts.


The stage order is today's (`pkg/pipeline.rs:120-165`), with the read half
moved to the final `data::snapshot` and the mint half kept at its position
(`exports::mint_rows` after published bodies, vtables, disposal and offers,
before the private roots). Before the published band lowers, `typecheck::own`
typechecks **all** own body roots (published and private; a field initializer
is never one — it is a template) and records every `TypedIr` in
`Build::body_ir`; then the bands lower. No body reads another's IR: each root lowers from its own IR, a generic
callee's specialization from the template table; `Build::body_ir` is
compile-local and dropped at snapshot. `stop_on_diags` runs after each stage
that can record a diagnostic. What is gone is the third parameter on every
line: no stage receives a handle on another package. A body's journey
through this schedule is `bodies::run` → the `Build::body_ir`
lookup (or template substitution for a specialization) → **lower**
(`lower::body`) → `Code::finish` → `Build::define_body`; own roots are
typechecked once by `typecheck::own` before the bands and are never re-walked. The old
`exports::mint_rows` stage is not a zombie: it lays the package's own export
rows (`MintRows { surfaces }`, one row per exported declaration — inherent,
generic, host and intrinsic declarations alike; no async start wrappers) and
`snapshot` merges them with `Bound.exports`' re-export/namespace rows into
`PkgCompiledData.surfaces`; there is no dropped return value.

#### Step 5 — `greet` typechecks `first` and records its template

The walk over `first`'s body, with `T` bound to its parameter row, records
this — keyed from birth, no ops:

```text
; greet's template for first<T>
b0  param xs        : Array(GenericParam(owner=first, T))
b1  param fallback  : GenericParam(owner=first, T)

n0  Local(b0)                                   : Array(GenericParam(owner=first, T))
n1  Call { recv: n0, target: Builtin(len) }            : i32      ← the receiver's kind is [T], so D9 decides
n2  Lit { value: 0 }                            : i32
n3  Binary { op: Eq, lhs: n1, rhs: n2 }         : bool
n4  Local(b1)                                   : GenericParam(owner=first, T)
n5  Return { value: n4 }
n6  Lit { value: 0 }                            : i32
n7  Index { recv: n0, index: n6 }               : GenericParam(owner=first, T)
n8  Return { value: n7 }
n9  If { cond: n3, then: [n5], else: [n8] }
```

`CallTarget::Builtin(len)` records the native: `[T]`'s `len` is
decided by the receiver's kind (`Array`), so it is not open. Open is reserved
for a bare `T` receiver (a struct/interface member lookup) or an interface
object whose concrete type is `T`; those are
decided when `T` is known. `greet`'s ordinary bodies (`len`, `shout`) went
straight on to lowering.

```text
greet's compiled data
  modules   m0 = index.rut
  surfaces  m0: Vec2 export, len export, first export
  decls     d0 Vec2   struct    export    fields x: f64 (public), y: f64 (public); methods []
            d1 len    function  export   (Vec2) -> f64
            d2 first  function  export   generic <T>   ([T], T) -> T
            d3 shout  function  private  (str) -> str
  types     t0 … t29  the fixed prefix (Keys seeded: Fixed for non-optional rows, Opt(Fixed(e)) for optional rows)
            t30  { key: Decl(NodeKey(greet, m0, d0)), kind: Struct { x: f64, y: f64 }, label: None }
            t31  { key: GenericParam(first, T), kind: Param, label: None }                 ← first's parameter row (open)
            t32  { key: Array(GenericParam(first, T)), kind: Array { elem: t31 }, label: None }   (open)
  bodies    b0  len      { key: Node(greet,m0,d1) [], code: Some(len_code) }
            b1  shout    { key: Node(greet,m0,d3) [], code: Some(shout_code) }
  templates first<T>   { decl: NodeKey(greet,m0,d2), params: [GenericParamKey(first,T)], ir: (above) }
  specializations   —
  host_rows []
```

`shout` is in `decls` although nobody outside can name it: a template may
call private helpers, so `decls` records everything. Its visibility is
checked on the surface, not by omitting the declaration.

#### Step 6 — `app` compiles alone

1. **Imports.** Each leaf resolves against `greet`'s surface: `shout` has no
   export row and is refused (I2) at the line — the program as written does
   not compile; the steps below follow the same program with `shout` struck
   from the import (a refused leaf binds nothing and is never read again).
   For `Vec2`, `app` **places** the key into its own table:

   > **Contract:** the implementation fragment is in §Contracts.


   `place_decl` substitutes `greet`'s `DeclSpec::Struct.fields` at
   `type_args` (`[]` for `Vec2`) — the same one way for a generic struct; the
   label is derived by `label` from the key; the row is interned with
   `intern_row(kind, key, None)`.
2. **`len(v)`.** `len` is `greet`'s body. `app` records a **shared body
   entry** — `BodyEntry { key: Node(greet,m0,d1) [], code: None }` — a
   reference into `greet`'s data, not a copy; lowering emits `Op::Call
   { func: b1 }`, where `b1` is `app`'s local body slot for it.
3. **`first([10, 20], -1)`.** The call site infers `T = i32`, finds the
   template in `greet`'s `templates`, substitutes (matching the exact
   `GenericParamKey { owner: first, param: T }`), calls `place` for every
   argument/return key (`?i32` as `Opt(Fixed(TY_I32))`), and lowers with
   the same pass `greet` used for `len`:

   ```text
   ; app's code for first<i32>      key Node(greet, m0, d2) [Fixed(i32)]
   ; params  r0 : [i32]   r1 : i32        ret: i32
    0 arr.len     r2, r0                    ; D9: an array's len is a Builtin op
    1 const       r3, 0                     ; D6: a literal typed i32
    2 eq.i32      r4, r2, r3                ; D4, D5
    3 br          r4, L0, L1
    4 jmp         L2
   L0:
    5 mov         r5, r1                    ; D1: i32 copies
    6 ret         r5
   L1:
    7 const       r3, 0
    8 arr.get     r6, r0, r3                ; D3: a primitive element
    9 mov         r5, r6
   10 ret         r5
   ```

   Had the call been `first([v], v)`, D1 would choose `mov.ref`.

```text
app's compiled data
  modules   m0 = index.rut
  surfaces  m0: (none — `main` is private)
  decls     d0 main (own)        — no copies of greet's Vec2/len/first
  types     t0 … t29 the fixed prefix
            t30 { key: Decl(greet, m0, d0), kind: Struct { x: f64, y: f64 }, label: None }  — placed from greet
            t31 { key: Array(Fixed(i32)), kind: Array { elem: i32 }, label: None }           — minted for the call
  bodies    b0 main        { key: Node(app, m0, d0) [], code: Some(main_code) }
            b1 len         { key: Node(greet, m0, d1) [], code: None }       — shared reference
            b2 first<i32>  { key: Node(greet, m0, d2) [Fixed(i32)], code: Some(first_i32_code) }
  specializations  { generic: NodeKey(greet,m0,d2), type_args: [Fixed(i32)], body: b2 }
```

Three kinds of body entry: **`main`** is `app`'s own; **`len`** is a
shared reference, one line pointing at `greet`'s body; **`first<i32>`** was
lowered here from `greet`'s template and is keyed by **`greet`'s**
declaration plus the arguments — which is what lets the Linker recognize it
later.

#### Step 7 — the Linker

> **Contract:** the implementation fragment is in §Contracts.


| package | local id | entry | key | outcome |
|---|---|---|---|---|
| greet | `t30` | `{ key, kind }` | `Decl{greet, d0} []` | claims `TypeId(41)`; its kind builds the program row |
| app | `t30` | `{ key, kind }` | `Decl{greet, d0} []` | maps to `TypeId(41)` |
| app | `t31` | `{ key, kind }` | `Array(Fixed(i32))` | claims `TypeId(42)` |
| greet | `b0` | `Some(code)` | `Node{greet,m0,d1} []` | claims fid 62 |
| greet | `b1` | `Some(code)` | `Node{greet,m0,d3} []` | claims fid 63 |
| app | `b0` | `Some(code)` | `Node{app,m0,d0} []` | claims fid 64 |
| app | `b1` | `None` | `Node{greet,m0,d1} []` | resolves to 62 |
| app | `b2` | `Some(code)` | `Node{greet,m0,d2} [i32]` | claims fid 65 |

Renumbering is in place, per kept body (contracts show the corrected
`map_type_ids`/`map_refs` shapes; the old `Ref::Slot { iface, method }` and
`self.slot` in a free function are gone — slots are per-package ordinals
mapped by `Numbering.slots`):

> **Contract:** the implementation fragment is in §Contracts.


**Why duplicates are expected.** `app` lowered `first<i32>` itself, and so
would any other package that calls it:

```text
        app
       /    \
    libb    libc      both call first([..], ..)
       \    /
       greet
```

`libb`, `libc` and `app` each lower their own copy and each record it under
`specializations`. The Linker sees three bodies with one key, keeps the
first in graph order (`libb`'s), and drops the other two. No package ever
knew about the others.

#### The finished program

```text
fn #0 … #61   builtin's functions
fn #62  greet · len          (Vec2) -> f64
fn #63  greet · shout        (str) -> str
fn #64  app · main           () -> nil
fn #65  app · first<i32>     ([i32], i32) -> i32
```

The VM boots this exactly as it boots a program today.

### More user examples — the cases the old draft left open

**1. An exported async function is its own body (the parked-stack law).**
`tasks` exports `async function ping(n: i64) -> i64 { return n + 1; }`; `app`
imports `launch_future` from `builtin`, `Logger` from `ink`, and `ping` from
`tasks`:

```rut
async function go(log: Logger) {
    let n = await ping(1);
    log.info(f"pong {n}");
}
offer function main() {
    let log = Logger::new("app");
    launch_future(go(log));
}
```

`tasks` compiles ONE body for `ping`: `BodyKey::Node { node: ping,
type_args: [] }`, whose declared signature (and `FuncCode.ret`/`DeclFacts.ret`)
is the element type `i64`; a call site's value is `Future<i64>`. `app`'s
`await ping(1)` emits `Op::MakeFuture` over that body's shared `BodyEntry {
key: Node(ping), code: None }` (producing `Future<i64>`), and `await` is one
`Op::Await { fut, dst }` and
the engine parks `go`'s task stack. There is no `AsyncStartWrapper` body, no
`#start@` function, and no frame/checkpoint type row; `async_basics.rs:611`
pins that no `#start@` function crosses the link.

**2. A generic struct with a method, instantiated only in the consumer.**
`base`:

```rut
export struct Pair<A, B> { public a: A, public b: B }
export function make_pair<T>(a: T, b: i32) -> Pair<T, i32> {
    return Pair { a: a, b: b };
}
```

`app` (deps: `base`) calls `let p: Pair<i32, i32> = make_pair(4, 5);`.
`base` never instantiated `Pair<i32, i32>`; its `types` has no row for that
key. `base`'s `DeclEntry::Struct` carries the **type template** — `fields:
[a: GenericParam(Pair, A), b: GenericParam(Pair, B)]` as `TypeKey`
expressions — and methods as `DeclSpec::Method` rows. `app`
places `TypeKey::Decl { decl: Pair, type_args: [Fixed(i32), Fixed(i32)] }`
by substituting those keys in `place_decl`, lays the fields, and the method
body key carries the struct arguments before the method arguments
(`Pair<i32,i32>::get` has `[i32, i32]`; a method's own generic
`Pair<i32,i32>::same<str>` has `[i32, i32, str]`). `place_decl` never looks for a row in the owner's `types`; it is
the same substitution `scratch_foreign_inst` did today
(`pkg/resolve/inst.rs:288-355`), now with key checks and the intrinsic
hidden-field rule.

**3. A transitive owner through a re-export.** `base` exports `hello` and
`Box`; `mid` (deps: `base`) writes `export { hello, Box } from "base";`
and `export * as inner from "base";`; `app` declares **only** `mid` and
writes `import * as mid from "mid"; mid::hello(b); mid::inner::mk(5)`.
`app`'s `CompileInputs.deps` is `{mid}`; `closure` contains `{base, builtin, …}`
because `mid`'s surface rows target `base`'s `NodeKey`s and `ModuleRef`s.
`mid`'s `surfaces` holds the name `hello` → `ExportTarget::Decl(NodeKey { pkg:
base, ... })`, `Box` likewise, and `inner` → `ExportTarget::Namespace(ModuleRef
{ pkg: base, module: base's root })`. `app`'s `import * as mid from "mid"`
leaf is a **namespace leaf on the named dependency's own root**:
`ImportTarget::Dep { pkg: mid, graph_node: mid, module: mid's root, decl: None,
namespace: true, alias: mid }`; binding walks `mid`'s `surfaces` and follows each row's
`ExportTarget` (`hello` → `base`'s NodeKey; `inner` → `base`'s root module).
Only a resolved named leaf whose surface row is `ExportTarget::Decl(NodeKey)`
stores that target's `pkg`/`module`/`node`. `closure` still contains `base`
(and `owner_of` searches `deps ∪ closure` and finds `base`'s data) because
`mid`'s surface rows target `base`'s keys/ModuleRefs; a package that only
searched direct deps would report `None`.

**4. Host rows, host-async families, launcher intrinsics, intrinsic rows.**
`tasks/src/index.rut` declares `export host function now() -> i64;` and
`export host async function probe(u: str) -> str;` (nested rows such as
`http::stream::http_body` at `pkgs/http/rut/src/stream/index.rut:14` work the
same way). `app1` and `app2` both call `probe`; each lowering synthesizes the
four host family thunks `HostFamily { of: NodeKey(tasks, m0, probe), family:
HostAsyncPart::Start | .. }`, defines their host-bound
`FuncCode`s and `HostRowRecord`s, and emits `Op::Call` on `__start` plus
`Op::HostFuture { dst, cell, poll: __yield, take: __take, cancel: __cancel }`;
both packages key the same family, the Linker keeps one fid per part, and the
registration strings spell `tasks::probe__start`, `…__yield`, `…__take`,
`…__cancel` from the key. `now()`'s thunk is `BodyKey::Node { node: now,
type_args: [] }` (declared base host row), keyed like any function. The
launcher intrinsically declared in `crates/rut-driver/builtin/src/launcher.rut`
(`launch`, `abort`, `sleep`, `race2`, `race_all`, `completer`, `resolve`),
package-private `export(pkg)` rows, lowers to one `Op::CallNat` each
(`intrinsic/launcher.rs`) — no host row, no engine frame/checkpoint/async-row
mint; `crates/rut-driver/builtin/src/async.rut` is the typed async surface
over them (`LaunchedFutureHandle`, `launch_future`, `sleep`, `Either2`,
`select2`, `select_all`, `Completer`, `completer`), re-exported from
`builtin`'s root.
A call to `StackTrace`/`Weak` intrinsic table rows is
`BodyKey::EngineNative(NativeId)`, reached from the declaration through its
`DeclSpec::Method.native` — the `NativeTable::lookup(owner, name)` hit the
binder recorded over the declaration's name ids; a member has no
`HostRowRecord`; a declared bodyless `intrinsic function reflect_*`
(`crates/rut-driver/builtin/src/reflect.rut:10-37`) is no table row — it is an
ordinary declared free row, keyed `BodyKey::Node`, and its
`FuncCode.host` is `builtin::{decl name}`. The registration strings do not
move.

**5. An interface object and a type alias crossing.** `base` exports
`interface Shape { function area(self) -> f64; }`, `struct Circle implement
Shape { ... }`, `export type Meter = i64;`; `app` declares a local `struct
Square implement Shape`, passes both to `total(s: Shape)` from `base`, and
imports `Meter` for its own signatures. `app`'s `types` gets
`TypeKey::IfaceObj(IfaceKey::Decl { decl: Shape, type_args: [] })` placed
through `place_iface` (its `IfaceEntry` descriptor is key-based, with local
TypeIds only after placement); `Shape`'s local iface id is in `app`'s
`Numbering` and vtable fills resolve through `DispatchRows`; `Meter` is a
`DeclSpec::Alias { target: AliasTarget::Type(Fixed(i64)) }` in `base`'s `decls` and its import
binds to the target key — no `TypeKey::Decl` row for `Meter` is invented.
A `?i32` argument (or `?T` after substitution) is keyed
`Opt(Fixed(TY_I32))` and placed to the boot row `TY_OPT_I32`; the key is
never `Fixed(25)`.

### Diagnostics

Every compile diagnostic is created as `OwnedDiag { pkg: Spec, diag: Diag }` — the `Diag` is born keyed by `PlaceCtx::diag`, its `file` the owner's module NAME key (the raw module file key `PkgFiles::diag` spells today), stored once; the
boundary labels it with `DiagLabels` from `PackageTable::label`
(`session/mod.rs:211-218`), using `diag_file(label, key)` over `diag.file` — the one
spelling `label_diags`/`diag_file` already use (`graph/walk.rs:717-740`).
A template-lowering diagnostic is owned by the template's package, not the
consumer's (`Build::err` takes the owner's provenance; foreign spans are
never looked up in the consumer's `PkgFiles`); `Program.name` and L1–L4
use the same labels.

| id | site | text / rule |
|---|---|---|
| C1 | the landed law; file import cycle | existing ``cyclic import: `{file}` is already being resolved`` (G7, `mods/edges.rs:392`) |
| C2 (unpositioned and unattributed: `Diag.file = None`, as the base renders a keyless diag; the consumer is named in the text) | `ProgramGraph::of_manifests`, an unresolvable manifest row | a NEW row, spelled here: `` `{consumer}` declares dependency `{name}` — nothing loaded answers it `` (no `ResolveError` row carries it today, `session/error.rs:49-115`; it replaces the loader's `NoModule` wording at the gate) |
| C3 (unpositioned and unattributed, as C2 — a cycle has no one owner) | `ProgramGraph::of_manifests`, a package cycle | today's ``cyclic import: `{dep}` is already being compiled`` (`graph/program.rs:234-242`; now unpositioned) |
| I1 | `resolve_imports`, an unresolved import head/leaf (G1/G2) | today's `graph/walk.rs:239-273` text, now labelled with `DiagLabels` |
| I2 | `resolve_imports` (per node) for a declared but unexported name / wrong visibility (G1/G2), and for a named or re-exported leaf whose const is not crossable (its target's `DeclSpec::Const` is not a crossable const — `ty` `f64` AND a `ConstValue::Float` value); a capability-gated I2 is refused in `bind::deps` from the compiled data's `gated` (the one gate for capability keys); a non-crossable const reached through a namespace (`ns::K`, an `i32` const on a namespace's surface — a namespace row has no import leaf to refuse at) is refused where its path resolves, in the walk's namespace-qualified lookup (`pkg/body/call/qualified.rs:491-501`, `fn_value.rs:361-371`), with today's `` `{ns}.{leaf}` — `{leaf}` is not exported by `{file}` `` text | today's texts — `pkg/bind.rs:60-75`'s `unbound_import_msg`; a module const: `` `{leaf}` is a module const — a module const does not cross packages; it binds only inside its own package ``; a gated import from an unconfigured capability is refused from the compiled data's `gated` |
| I3 | `resolve_imports`, a cyclic re-export (G5) | today's ``cyclic re-export — `x` re-exports itself through `a` -> `b` -> `a` `` (`graph/walk.rs:316-333`, `:537-553`) |
| I4 | Phase 7 graph gate after the module-path rekey, a doubled module spelling (`x.rut` beside `x/index.rut`) | names both module paths (`ModuleTree::doubled`); the gate reads `pkg.modules.doubled()` and emits I4 instead of `Pkg::load` row-index asserting; before Phase 7 the tree cannot report doubles |
| L1 | the Linker, a shared (`code: None`) body entry no package compiled | ``nothing defines `{owner}`'s `{decl}` — its body compiled nowhere`` |
| L2 | the Linker, a declared pair with an unfilled slot | today's text unchanged (`graph/emit.rs:662-667`) |
| L3 | the Linker, an unsettled reference | today's ``{site} carries type id {id}, which names no row`` (`graph/emit.rs:680-684`), generalized to every reference kind; fid/slot/iface/const included |
| L4 | the Linker, before `Program::finish`, two kept `BodyKey` sites render one `FuncCode.host` registration string | ``host registration `{string}` is rendered by both `{body_key_a} ({decl_a} in {pkg_a})` and `{body_key_b} ({decl_b} in {pkg_b})` ``; scan runs after pass 1's key assignment (one kept body per key); `Linker::link` returns `Err(vec![diag])` before `finish`; an `EngineNative(NativeId)` site has no declaring `NodeKey` — it names its `NativeEntry`'s `builtin::{host}` where the format says `{decl}` (so the format is total) |

Unchanged: every diagnostic a package's own compile records — but for one
declared delta: an `Index` or `ForOf` over a bare type parameter is refused
in the walk (`` `{name}` has a bare type parameter for its element type — a
template cannot index or iterate it ``), where the base compiles it by
accident (the element type is a stub row; `for (let x of xs)` with `xs: T`
runs only while the body ignores `x`). A broken
exported generic body is refused **by its owner** when its template is
typechecked, whether or not anything instantiates it. A diagnostic that
depends on `T` is recorded by the compile that lowers the specialization,
against the owner's span, and is rendered with the owner's label and text:
today the owner's `Emitter` holds the `PackageTable` and `label/lib:1:1`;
here the `OwnedDiag` carries the owner's `Spec` and the module name resolved
from the owner data's `ModuleRow.module_path`, and `compile_pkgs` labels
it with `DiagLabels`. `Compiler::render_diags` already builds the source
map for every loaded package by `diag_file(label, key)`
(`session/mod.rs:348-361`), so a foreign diagnostic renders exactly as if
the owner had raised it.

### Acceptance criteria

1. `rg -n '\b(Emitter|TyEmitter|ask_ty|lend_program|InPkg|InstKey|ModuleExports|ExportedFn|ExportedType|ExportedIface|ExportedInherent|ExportedGenericFn|ExportedConst|ExportedMethod|ExportedNamespace|CompiledPkg|reserve_scratch|mint_member_stub|defer_value|module_ids|HostThunk)\b' crates/*/src`
   is empty, and no deleted identifier survives as an alias, deprecated re-export or shim. There is no retired-spelling registry: `RETIRED_SPELLINGS`, `RETIRED_PHRASES` and the retired-word lists are deleted with their last reader; gates check only active forbidden tokens.
2. `rg -n '\bDoc\b|\bAst\b|PkgFiles|PkgScope' crates/rut-compiler/src/typed crates/rut-compiler/src/keyed crates/rut-compiler/src/link` (the typed IR, compiled data and Linker are source-free; `pkg/lower` holds the own `PkgScope` crossing context)
   is empty: the typed IR, compiled data and Linker name no source and no tree
   (`pkg/lower` may name the own `PkgScope` crossing context). `crates/rut-compiler/tests/keyed_law.rs` pins it.
3. `rg -n '\bOp::' crates/rut-compiler/src/pkg/body` matches nothing: the
   typecheck half emits nothing.
4. `rg -n 'Types::new\(\)' crates/rut-compiler/src` answers exactly one
   site, inside `pkg/pipeline.rs`.
5. `crates/rut-driver/tests/keyed_link.rs` passes:
   `a_diamond_keeps_one_body_per_key`, `a_shared_body_resolves_to_its_owner`,
   `same_named_declarations_in_two_packages_keep_their_own_bodies` (still `44`),
   `the_program_is_identical_across_runs`, `a_shared_body_nobody_compiled_is_one_diagnostic`,
      `two_packages_awaiting_the_same_async_body_keep_one_row`,
   `a_host_row_is_keyed_by_its_declaration`,
   `two_consumers_of_one_host_async_row_keep_one_family`,
   `an_intrinsic_thunk_is_an_engine_native_and_a_declared_intrinsic_is_a_node`,
   `a_reexport_origin_is_in_the_reference_closure`,
   `a_generic_in_mid_returning_base_pair_places_in_app`,
   `two_packages_with_different_interface_orders_keep_distinct_slots`,
   `duplicate_import_paths_share_one_decl_and_one_body`.
6. `crates/rut-driver/tests/templates.rs` passes:
   `a_specialized_body_equals_the_directly_compiled_one` (the frozen
   digests over every generic fixture), `a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer`,
   `a_lambda_inside_a_generic_specializes_per_enclosing_substitution`,
   `an_async_block_inside_a_generic_body_specializes_with_the_enclosing_substitution`,
   `a_private_generic_helper_is_in_the_exported_template_closure`,
   `a_shadowed_struct_and_method_generic_do_not_collapse`,
   `an_instantiation_cycle_is_one_diagnostic_with_the_owner_label`.
7. The module graph law is untouched: `crates/rut-driver/tests/specifiers.rs`
   passes as landed (the doubled-spelling diagnostic names both paths).
8. Every digest in `crates/rut-driver/tests/compile_bytes.rs` is unchanged
   through Phase 3; from Phase 4 on it is re-pinned only where a phase's
   declared delta moves it, and the delta is written beside it.
9. `crates/rut-driver/tests/one_body.rs` passes:
   `a_private_function_with_an_interface_parameter_compiles_once`,
   `a_callee_with_an_interface_parameter_keeps_its_indirect_calls`,
   `a_dead_private_function_with_an_interface_parameter_is_still_checked`.
10. The gates in §Gates are green at the end of every phase.
11. `rg -n '\brow_of_key\b|ModuleEdges::key_of' crates/*/src` is empty, and
    `.key(` names no module door under `crates/rut-compiler/src` or
    `crates/rut-lsp/src`: a module's name is `name_of` of its module path
    and no row is found through it. `ModuleTree::row_of_stem` calls
    `ModuleEdges::probes`, not a re-spelled order. Through the module-tree
    phase the nine digests and every diagnostic text are unchanged.
12. `crates/rut-compiler/tests/keyed_law.rs` pins K18 as source gates and
    public behavior: source gates assert `TypeEntry` has exactly the fields
    `key`, `kind`, `label` (no `open` field — a row is open iff
    `key.mentions_generic_param()`), that `label` is `Some` only on a
    `CaptureCell`/`Derived` row, that the Linker skips open rows, that no
    canonicalizer exists (`rg -n 'fn canonical' crates/rut-compiler/src` is
    empty) and `Fixed(TY_OPT_` is spelled nowhere under `crates/*/src`, that
    `Keys` is boot-seeded with both shapes, and that `Types::key_of`'s boot arm answers
    `Fixed(id)` for a non-optional row and `Opt(Fixed(e))` for an optional
    one; `rg -n 'types::Inst\b|\.inst\b' crates/*/src` is empty (comments
    included). Public-driver behavior tests assert the label spellings
    (`Pair<i64, str>` for `Decl { Pair, [i64, str] }`, `#T` for a
    `GenericParam`, `Array<i32>` for `Array(i32)`, `Future<Either2<A, B>>`
    from the `Future` key, `?i32` from `Opt(Fixed(TY_I32))`, and the stored
    label for `CaptureCell`/`Derived`) through `Program`/`type_name`; no test
    reads `pub(crate)` state.
13. The module path has one spelling (module-tree phase):
    `rg -n '\.record\(|\bmod_path\b|doc_mod_path|own_records|\brecord_of\b|\.file\b|from_record\b|\|record\|'`
    on the addressed module-path sites is empty (the checked list includes
    `DepMod.file` → `module_path`, `Stamp.module` → `package`, `Stamp::key_of`
    → `name_of`, the prelude's `mod_path`, and `add_row(module_path)`), and
    so is `rg -n "record's|RECORD|record →|root-relative record" AGENTS.md docs/src/reference/modules-and-visibility.md`
    — *record* names no file.
14. `crates/rut-compiler/tests/keyed_law.rs` pins the contract closure as
    source gates and public behavior: every type/function named in
    §Contracts is defined there or is an existing qualified type; every
    `TypeKey`/`IfaceKey`/`BodyKey`/`DeclSpec` match in the contracts is
    exhaustive (source match arms); `Types::place` has an arm for every
    `TypeKey` variant; `Local*` newtypes index their own tables and the
    Linker maps only closed rows; no canonicalizer exists and `Keys::record`
    checks `Fixed(TY_OPT_*)` in debug builds (the `Fixed(TY_OPT_` source grep
    is the release pin); `Keys` boot seeding has both shapes; and
    `Types::key_of` answers `Fixed(id)` for a non-optional boot row and
    `Opt(Fixed(e))` for an optional one. Public-driver behavior tests cover
    the same laws through `Program`; no test reads internal state.
15. Diagnostic tests pin owner-labelled template errors:
    `crates/rut-driver/tests/templates.rs` prints `lib:1:1` for a
    `T`-dependent error raised in a consumer's specialization, and the
    `OwnedDiag` boundary leaves no unlabelled compile diagnostic;
    `Program.name` is the root label; `check_program` gates every loaded
    root, not only the entry root.

---

---

## The law / decision cascade (binding on the implementer)

**K1 — A package compiles alone.** `pkg::compile(pkg, inputs, names) ->
Result<PkgCompiledData, Vec<OwnedDiag>>` is a function. Its only view of
another package is the `CompileInputs` the graph hands it — `deps` (the
manifest-declared direct set), `closure` (the reference closure) and
`imports` (the resolved index), each `BoundDep` borrowing a
`PkgCompiledData`. It borrows no other package's scope, AST, table or sink.
One compile is alive at a time; packages compile in topological order.

**K2 — Keys name; local ids reference.** Every table entry a package's data
stores has a key and is referenced by its local id; key expressions may also
be spelled inline in declarations, type templates and typed IR. No program
id exists before the Linker **except the shared boot prefix** (`Fixed`, K14);
no two packages' local ids are ever compared. `LocalTy`, `LocalBody`,
`LocalIface`, `LocalConst` and `LocalSlot` are the compiled data's table
wrappers (a declaration has no local id — it is read by its `NodeKey`);
`TyKind`/`FuncCode` inside the compiled data carry
local table indices by contract and `IfaceEntry.desc` is `IfaceDescKeys` (keys, until the Linker builds `IfaceDesc`; the snapshot converts 1:1), and a source
gate/test asserts every index is in its own table rather than claiming the
type system makes the two id kinds unforgeable.

**K3 — A key names a source node.** `NodeKey { pkg, module, node }` is the
one program-wide identity of a source node — a declaration (function,
method, struct, enum, interface, alias, const, host row) and a body-bearing
expression (a lambda, an `async { }` block) alike. `NodeId` is `{ kind:
NodeKindId, idx: u32 }` — the triple `InPkg<T>` carries today. `InPkg<T>`
dies; `InFile<T>` stays. The module is a `ModuleId`, the owner's row index,
not its path — for performance: a key carries a `u32` there and compares as
an integer, and the path is stored once, in the owner's `modules` row. A
dependency's `ModuleId` means nothing outside that dependency's rows: every
reference takes it from the dependency's own tree or data and never computes
it (the author's decision). `ModuleRef { pkg, module }` qualifies a module
where no declaration is named.

**K4 — The Linker alone mints ids.** It assigns program ids to keys once
(types, interfaces, consts, bodies — all assignments before any row is
laid), lays each row/descriptor from the first package that showed the key,
and renumbers every reference through its package's `Numbering`. Nothing
after it renumbers, and nothing before it mints a program id (K2's boot
prefix excepted).

**K5 — One body per key ships.** Duplicates are removed by key; the copy
kept is the one compiled by the earliest node in topological order.

**K6 — Generic bodies cross as templates.** A *generic* is a declaration; a
*template* is the typed IR its owner records from that declaration's body,
typechecked once. `PkgCompiledData.templates` is the transitive closure of
generic templates reachable from FOUR root sets: exported generic functions;
every public BODIED method of EVERY declared struct — exported or not, as
the base's `roots::templates` iterates it (`pkg/roots.rs:234-242`) — whose
owner or method is generic (a private generic implementor's vtable fill is
a body somebody must compile: `build_vtables` is a body-ask site); every
struct's field initializers (each a template over its struct's parameters);
and every generic an own body root may specialize (private generic helpers
included). The closure also follows a type key into its declared
conformances: every `TypeKey::Decl` occurrence a root's IR, a template or an
exported declaration mentions brings in the implementing methods' templates
(a placed type declares a vtable fill for each pair, `public(pkg)` methods
included), while a non-`public` generic method whose type nothing mentions
stays latent. A consumer that meets a generic's call **substitutes** the
template (exact `GenericParamKey` leaves) and **lowers** it in its own
compile, then records it under `specializations`; a cycle is refused by the
in-progress stack.

**K7 — The typed IR is typed, keyed and op-free, and open exactly where
`T` matters.** Rules T1–T4 (§Expected behaviour). Its node set is the
inventory table: one node per form the walk dispatches on, including `Assert` (the nil-checking field read; `Error` is the only never-lowered form, `Self` lowers to the receiver binding).

**K8 — Lowering decides code shape, and it decides in a compile.** The
per-body decisions of §Measured M1 — D1–D18 without D16, and D20's
type-dependent verdicts — are made by the lowering pass (or by the owner's template
typecheck where the owner can decide them) and nowhere else. D19 (releases)
is derived later by `Program::finish`. Lowering has two triggers — a
package's own body and a specialization — and never the Linker.

**K9 — Crossing has two operations and five read doors.** A fact about
another package's type or interface enters a compile only through
`Types::place` / `place_iface` (which lays the row or descriptor by key,
substituting the owner's declaration at `type_args` — the one way, never a
row of the owner's `types`); a fact about a concrete type's members only
through `PlaceCtx::member`; lowering's declaration, target, registration,
template and body-key facts only through the five `PlaceCtx` read doors
`decl`, `template`, `decl_facts`, `registration`, `body_key` — one door per
question, each branching inside on `key.pkg == ctx.pkg`. There is no carried
row, no re-spelled id, no second table of a dependency's types, no `own_*`
twin of a read door, and no second "lay from the owner's template" path
beside `place`.

**K10 — The link reads data only.** `link/` and `keyed/` name no `Doc`,
`Ast`, `Pkg`, `PkgFiles` or `PkgScope`. Names in data stay session-global
`IdentId`s with their `Name.text` sidecars. The one non-name string a key
renders is the embedder's registration string, produced by
`registration` onto `FuncCode.host`; it is never a key or a lookup key.
The Linker receives `DiagLabels` (built from the session's label rule)
and the data's `ModuleRow.module_path`; it reads no loaded source.

**K11 — The module graph is a DAG, and a module is its file.** An import
cycle between files is refused by the landed law (G7); this plan leaves that
as it landed. The graph is verified, not ordered. `ModuleTree`'s rows are
keyed by the module path — the file's path under `src/` (`index.rut`,
`a/b.rut`, `a/b/index.rut`) — and keep today's order: the root first, then
by the module's name, so no `ModuleId` moves. The stem is the module's NAME:
`ModuleEdges::name_of` derives it when source spells one (a diagnostic's
file label or text, a host row's registration string, a capability key),
and it is never a row's identity; the only stem door is
`ModuleTree::row_of_stem`, which calls `ModuleEdges::probes` (never
re-spells the probe order). The two spellings of one name are refused twice:
at the specifier (the landed law) and by `add_row`, which records the doubled
spelling (`ModuleTree::doubled`) — an empty list after a clean compiler
load, a diagnostic naming both module paths when staged input carries both
(not a panic), and a reported list in the editor.

**K12 — The ProgramGraph is the manifests'.** Every `deps` row (and the root's
`dev-deps`) is an edge; the prelude is every non-prelude node's virtual
dependency; `of_manifests` takes a roots slice so `check_program` gates
every loaded root. The reference closure of data (`closure`) is a
`CompileInputs` fact derived from surfaces/templates, not a graph edge.

**K13 — The proof covers every reference.** `unsettled_ref` visits fid,
slot, interface id and const index beside `TypeId` — every carrier §Current
situation 5 lists, the parked-stack ops included (`MakeFuture.func`,
`HostFuture.{poll,take,cancel}`, `MakeFutureI.slot`) — and `Op::map_refs`
hands a closure exactly those operands; the Linker runs it and the
declared-fill check before `Program::finish()`.

**K14 — The fixed prefix never moves, and names never move.** The VM
compares program type ids with the prefix's constants and finds rows by
name id (§Measured M7); the Linker keeps both as they are. The names that
are identity for the VM are three — `DisposalContext`, `Value`, `Tuple` —
plus the member names on fields and enum members; each is a declaration's
or a family's, so the label law spells the same id (K18). `Types::new()`
seeds `Keys` with two shapes: `Fixed(id) <-> id` for every non-optional boot
row and `Opt(Fixed(e)) <-> opt_row(e)` for every optional boot row; boot rows
never enter through a row-creating door, and `Types::place` maps a
non-optional `Fixed` key to its own id and `Opt(Fixed(e))` to `opt_row(e)`.

**K15 — Vocabulary.** The intermediate is *the typed IR* (`typed/`); the
pass that makes code of it is *lowering* (`pkg/lower/`); the compiled
artifact is **`PkgCompiledData` / the compiled data** (`keyed/`), and the
stage that answers it is `pkg::data::snapshot`; *record* names the
language's struct/record literal and the one-record law, never the compiled
data and never a module's file — a plain data record (`Template`,
`HostRowRecord`, a row of the plan's own) is a *record* too. A *template* is
the `Template` record — its `ir` is typed IR — produced by
`pkg::templates::typecheck`; *to place* is `Types::place`/`place_iface`; *to
define a body* is `Build::define_body` (the body sink is never called
`place`). *To mint* is to create a row or an id at its home: a package's
compile mints its local rows and ids (`intern_row`, `push_row`, `body_slot`,
`define_body`, `FnScope::bind`'s `BindingId`, a body's capture cell), and
the Linker mints program ids; `exports::mint_rows` keeps its name as the
stage whose minted rows are a package's own export rows. The Linker
**numbers** keys — it assigns each closed key one program id — and
**renumbers** references — it rewrites the local ids of a kept body to
program ids. `walk` names `GraphWalk` or the body compiler's typecheck walk,
never a bare Linker loop. `phase` names the plan's phases (Part I's A1–A3
and the keyed Phases 0–7 — Phase 2 in Parts A and B, Phase 5 with a Part B); the compile/link split is two
*halves*. The retired spellings are the identifiers they name: `TypeKey::Own`
and `TypeKey::Synthetic` die (`ImportTarget::Own` stays, gaining `decl`/`alias`; `OwnNamespace` is its new sibling);
local rows are `Future`/`CaptureCell`/`Derived`; the old `Instantiation`
record is `Specialization`; `LocalFn` is `LocalBody`; `Unit` and *scope id*
name nothing in `rut-compiler`. *Park* lives in the parked-stack law, *mirror*
only in AGENTS.md's "no mirrors" law, and *stub* in the
stub-signature law and the placeholder stubs the phases delete. A module's
*module path* is its file's path under `src/`, spelled `module_path` in
every structure that carries it — `ModuleSource`, `ModuleTree`'s row,
`ModuleRow`, the editor's `Stamp`; *record* names no file. A module's *name*
is the stem of its module path (`ModuleEdges::name_of`) and rides no "path"
word; *key* names identity — `NodeKey`, `TypeKey` — and a module's identity
is its module path, never its name.

**K16 — One body per key; the call site is the specialization site.** A
non-generic source body has one `BodyKey::Node` body, compiled once whether
private or exported; a call through an interface-typed parameter is
indirect in it. An async function also has just its one `BodyKey::Node` body;
a generic has one body per `type_args`. No body is spliced into another: a
call through an interface-typed parameter is indirect (`CallI`) in the
callee's one body, whatever its size; it never produces a second body under
a split key.

**K17 — What dies, in the change that replaces it.** There are no
backward-compatibility paths: a deleted type, function, field or spelling is
removed outright in the phase that lands its replacement, with no alias, no
re-export, no `#[deprecated]` shim, no dual pipeline and no retired-spelling
registry; the plan's own `RETIRED_SPELLINGS`/`RETIRED_PHRASES` gate lists are
dropped in Phase 2.

| area | what dies |
|---|---|
| graph | `Emitter` and all of `graph/emit.rs`, `graph::emit::Instantiation`, `GraphWalk` (replaced by `compile_pkgs`), `CompiledPkg` (replaced by Node::Compiled(PkgCompiledData)) and its `.scope`, `take_compiled`/`put_compiled`/`put_node` |
| capability | `TyEmitter`, `ask_ty`, every `emit: &mut Emitter` parameter, `FnCompiler.emit` |
| emission in the walk | every `Op::` construction and every `emit(` under `pkg/body/**` (257 `emit(` sites in 42 files); they move to `pkg/lower/` |
| placeholder stubs | `reserve_scratch`, `mint_member_stub`, `defer_value`'s `ConstRaw { 0 }`, `scratch_program`, `copy_host_sigs_from`, `Build::scratch`, `Types::rollback` and the check's use of `TypesMark` |
| sink | `ProgramBuild` (`pkg/sink.rs`); `Build::{lend_program}`; `Build::place` → `Build::define_body`; `Build` owns the package's code outright |
| keys | `InPkg<T>`, `FnKey`, `InstKey`, `Inst`, `SigKey`, `TemplateDecl`, the `InPkg<AnyHandle>`-keyed maps on `Types`; `FnKey::HostThunk(Name)` (replaced by `NodeKey`/keyed `BodyKey`; `BodyKey::HostFamily { of, family }`, `EngineNative(NativeId)`) |
| imports | `ImportTarget::Dep { node, module, decl: DepDecl }`'s `DepDecl` classification (`graph/imports.rs:46-61`) — replaced by the typed `ImportTarget::Dep { .. }` verdict and the compiled-data `gated`/const reads |
| scope declaration records | the old `AliasTarget` (`pkg/scope/decls.rs:471`, replaced by keyed `AliasTarget`), the `FieldRow` tuple alias (`pkg/scope/decls.rs:404`, replaced by the keyed `FieldRow`), the `FuncShape` of `pkg/body/code.rs:136` (replaced by the key-typed `FuncShape` in `pkg/lower/mod.rs`) — the new records take the names; the plan's `typed::ir::IrNodeData` is named apart from `graph::program::Node`, `module_tree::Node` and `rut_ir::types::crossing::Node`, which stay |
| the instantiation queue | `mono::drain` and every enqueue door: a specialization is lowered where it is asked (`templates::specialize`); `pkg/mono.rs` keeps the dispatch tables |
| names on rows | `Types::name` (`pkg/state/types.rs:28`, ~190 readers) and the seven `TypeComposing` label renders: every reader asks `PlaceCtx::ty_name`/`FnCompiler::ty_name`, one door over `label` (K18) |
| exports | `ModuleExports`, `ExportedFn`, `ExportedConst`, `ExportedType`, `ExportedIface`, `ExportedInherent`, `ExportedMethod`, `ExportedNamespace`, `ExportedGenericFn`, `Reexports` (`pkg/bind.rs:103`, dies with `Bound`); `MintedExports` (renamed `MintRows`); `pkg/exports.rs`'s snapshot position; `ProgramOutput.exports`; the module-name forward door — `module_ids`, `ns_module_path` (`pkg/bind.rs`), `fn module_path` (`pkg/exports.rs:921`) — and `BoundDep.records` (these die in Phase 5; the module-tree phase must not rename them) |
| type asks | `Emitter::instantiate` and the two `ask_ty` sites (`resolve/inst.rs:216`, `:264`); the carried-row placement in `pkg/bind.rs`; the separate `scratch_foreign_inst` lay path beside `place` |
| graph | the import-site/site-less collection split in `ProgramGraph::collect`; `Pkg::load`'s row-index `assert!` (`session/load.rs:232,240`) on a doubled stem becomes Phase 7's `add_row(module_path)` + `ModuleTree::doubled()` and the gate's I4 diagnostic |
| origins | `Inst.iface_origins`; the call site's origin minting (`pkg/body/call/free.rs:260-281`, `call/inherent.rs:293-301`, `call/free.rs:405-429`); the per-parameter origin binding at a body's start (`pkg/body/compile.rs:338-341`); the call-site-shaped skip in `roots::private` (`pkg/roots.rs:173-186`). There is no inliner. Origin counting on LOCAL bindings stays (`pkg/body/fn_scope.rs:29-34`) |
| proofs | `unsettled_id` (→ `unsettled_ref`); `rut-ir`'s `pub enum TypeSite` (`program/walk.rs:26`, re-exported `program/mod.rs:15`; `tests/type_sites.rs`) stays — the table vocabulary `unsettled_ref` walks |
| type rows (K18) | `RutType.inst` and `types::Inst` (`crates/rut-ir/src/types/kind.rs:128-136`); the `inst` arm of `RutType::for_each_type_id` (`crates/rut-ir/src/program/walk.rs:104-109`); `TypeTable::intern`'s scan on `(name.id, inst, kind)` (`crates/rut-ir/src/types/table.rs:103-110`); the seven label renders where the row is made (`pkg/state/composing.rs:111`, `:125`, `:145`, `:158`, `:185`, `:196-214`, `pkg/resolve/inst.rs:386-393`). `TypeEntry.row` never existed; it is deleted from the prose |
| module tree (Phase 7) | the stored stem (`ModuleTree`'s `Node.key`), `by_key`, `row_of_key` (→ `row_of_stem`), `ModuleEdges::key_of` (→ `name_of`), `ModuleTree::key` and `segments` (→ `name`, `name_segments`, derived), `PkgFiles::key` (→ `name`), the editor's first-wins-by-stem row and its own duplicate count (`own_records` → `own_module_names`); `DepMod.file` → `module_path`; `add_row(file)` → `add_row(module_path)` (all `Stamp.*`/prelude renames are substep 7b) |
| the module path's spelling (Phase 7) | `ModuleTree::record` and `Node.record` (→ `module_path`), `ModuleSource.file` (→ `module_path`), the editor's `Stamp.record` and `check.rs`'s `record` (→ `module_path`), `record_of` (→ `module_path_of`); `Stamp.mod_path` (→ `module_name`), `check.rs`'s `mod_path` and `doc_mod_path` (→ `module_name`, `doc_module_name`); the word *record* for a file in the code's comments, `AGENTS.md` and the book. `BoundDep.records`/`ns_module_path`/`fn module_path` are already gone in Phase 5 and are not renamed here |
| tests | `emit_instantiation.rs`'s "beside its owner" order pins and its `row.inst` read (`:156-166`); `type_sites.rs`'s `inst: Some` row (`:122-131`); `modules.rs:221-225`; the nine `compile_bytes` digests (re-pinned from Phase 4 on, each with its declared delta); the `CompileInputs`/`BoundDep`/`ProgramGraph` signatures in tests |

**K18 — A laid type row is a key and a kind.** `TypeEntry { key, kind,
label }`: the `kind` is what the type is, the key is who it is, and nothing
else about a type is stored; a row a `GenericParam`/template mentions is
open (`key.mentions_generic_param()` — kept in its table, never numbered or
placed). A row's label
is derived from its key by one function with a `LabelNames` context — except
a `CaptureCell`/`Derived` row, whose key cannot derive the whole label and which stores it.
`RutType.inst` dies, and a reader that today asks a row's `inst` asks
`Types::key_of`. No key or row carries a rendered label otherwise.
Compile-side readers of a type's name — the diagnostics of `pkg/body/**`,
`pkg/resolve/**`, `pkg/declare/**` and `graph/imports.rs` that today call
`Types::name` (~190 sites) — ask one door instead: `ty_name(&self, ty: TypeId)
-> Name` on `FnCompiler` and on `PlaceCtx`, one body
(`label(&types.key_of(ty), types.stored_label(ty), &CompileLabels { scope,
inputs, stored: types.stored_labels() })`); `Types::name` dies and
`TypeComposing` renders no label (a composed row's label derives from its
key). The migration is Phase 5 step 3's.

**Decisions taken by default** (the author may overturn any before Phase 1):

| # | decision |
|---|---|
| 1 | the kept copy of a duplicated body is the earliest node's (K5) |
| 2 | `NodeId` is `{ kind, idx }` — the node's address, the pair `InPkg<Handle>` carries once it names more than one node kind (`AnyHandle`, `crates/rut-ast/src/ast/handle.rs:199-202`); one arena per kind, so an index alone collides |
| 3 | program function order = packages in topological order × local body order, duplicates skipped; local body order is reservation order (`body_slot`) |
| 4 | the export snapshot's **read** half moves to the end of the schedule; its **mint** half (`exports::mint_rows`, returning `MintRows`) and the two root bands keep today's positions, so each package's body order is unchanged: `host::lay` → `bind::deps`/`must_bind` → `declare::all` → `typecheck::own` → `templates::typecheck` → published `bodies::run` → `build_vtables` (pass 1) → `disposal_impls` → `record_offers` → `mint_rows` → private `bodies::run` → `closed_unions` → `build_vtables` (pass 2) → `data::snapshot` |
| 5 | module rows keep today's order — the root first, then by the module's name — so no `ModuleId` moves (K11) |
| 6 | a template carries owner-resolved `pos` and owner `ModuleFileSpan`s; `Code::finish` does not resolve a foreign template's spans through the consumer's files; a specialized body's `FuncCode.spans` carry the owner's module file key (owner-qualified, as a cross-module body's own file is pinned today, `parsed_once.rs:369-408`), and `OwnedDiag` carries the owner `Spec` for rendering |
| 7 | the name table stays a parameter of the doors that intern |
| 8 | **a generic has a template; the template closure includes private generic helpers reachable from an exported generic.** A generic called inside its own package may be specialized by its owner; no eager body is emitted for a template |
| 9 | a closed-union exported generic keeps its enumeration (`enumerate_closed_unions`), now reading the package's declarations/templates instead of `ModuleExports`; the `closed_unions` stage specializes each enumerated instantiation through `templates::specialize` at once — there is no queue |
| 10 | `ModuleExports` and the `Exported*` rows die; their successor is `surfaces` (per-module export surface with re-export/alias/namespace rows, edge visibility and `gated`) plus `decls` (own declarations only), `types`, `ifaces` and the rest of the compiled data |
| 11 | the Linker is crate-private; the root public face gains `DoubledSpelling` (33 → 34 names) pinned by `public_face.rs` |
| 12 | parallel compilation stays unscheduled |
| 13 | **the shadow judge.** In Phase 2 every body is compiled twice in debug builds — emitted by the walk, lowered from the recorded typed IR into a private scratch `Types`/`Build` — and the two must be equal. It is a one-phase differential under `src/` that the test-home gate's token list cannot see; it dies at the flip in Phase 3 |
| 14 | **no mirrored op enum.** Concrete code is `FuncCode` over the package's own tables; the Linker rewrites its ids in place. The compiled data's table wrappers use `Local*`; its `TyKind`/`FuncCode` carry local table indices by contract and `IfaceEntry.desc` is `IfaceDescKeys` until the Linker builds `IfaceDesc`, and a gate/test asserts every index is in its own table rather than claiming the type system prevents confusion |
| 15 | an open (`GenericParam`/template) row — one whose key `mentions_generic_param()`; `TypeEntry`/`IfaceEntry` store no `open` flag — is **kept** in its table with its stable local index; the Linker skips it, a consumer never places it; no row is removed from a `Vec` |
| 16 | **parked-stack async**: async bodies are ordinary `BodyKey::Node` bodies; async calls lower `Op::MakeFuture`/`MakeFutureI` over the callee body fid; `await` is `Op::Await`; a host async call lowers `Op::Call` to `HostFamily { of: decl, family: HostAsyncPart::Start }` plus `Op::HostFuture { dst, cell, poll: __yield, take: __take, cancel: __cancel }` over the four `HostFamily` thunks; launcher intrinsics (`launch/abort/sleep/race2/race_all/completer/resolve`) lower to `Op::CallNat`; no weave/engine-frame/checkpoint/async-row machinery exists; the Linker folds equal keys |
| 17 | bodies nothing references still ship, as dead private functions ship today. The Linker sees every reference, so dropping them is a reachability pass it can grow later (tree shaking); it is not in this plan |
| 18 | a `CaptureCell`/`Derived` row stores its label (`TypeEntry.label = Some` only for those); every other row's label is derived by the one label law with `LabelNames`; `Future<T>` is structural (`TypeKey::Future(Box<TypeKey>)`, `TyKind::Future { elem }`); no label is interned at the link (K18) |
| 19 | **`ModuleSource.file` is renamed with the rest** (Phase 7): the datum's one spelling is worth 32 struct literals — 4 under `crates/*/src`, 27 under `crates/*/tests`, 1 under `examples/05-todolist-web/src/mount.rs` (36 `ModuleSource {` grep lines: the 32 literals and 4 test `fn` signatures) — and all read sites (`session/load.rs:211`, `:213`, `:217`; `session/files.rs:49`; `rut-driver/src/builtin.rs:81`, `:84`; `rut-driver/src/program.rs:383`, `:431`; `rut-driver/src/pack/dir.rs:514`). *Record* keeps only the language senses (the one-record law, a record literal) |
| 20 | host keying: a declared host row's base thunk is `BodyKey::Node` (its node); a `host async function` call's four family thunks are `HostFamily { of: the called row, family: HostAsyncPart }` (one of Start/Yield/Take/Cancel; never a string-derived sibling `Decl`); `reflect_*` host-backed intrinsic free rows are `BodyKey::Node` host thunks; only `StackTrace`/`Weak` intrinsic-table members are `EngineNative(NativeId)`; launcher and codec/panic free rows are `InlineLowered` and own no `BodyKey` body. The registration string is rendered onto both `FuncCode.name` and `FuncCode.host` by `registration`; the embedder's spelling `pkg::net::connect` does not move |
| 21 | the compiled data's export surface is `surfaces: Vec<ModuleSurface>` (`ExportRow { name, vis, target: ExportTarget::{Decl(NodeKey), Namespace(ModuleRef)}, gated }` — no `crossable` field: a const's crossability is derived from the target's `DeclSpec::Const`); re-export rows, namespace rows, edge visibility and `gated` live there; `decls` holds own declarations only |
| 22 | declaration records carry what the binder/member door read: `gated`, `linkage` on type decls, `impls` and visibility-filtered `crossable_impls`, methods as `DeclSpec::Method` rows with `vis`/`marker`/generics/params/ret/requires, aliases as `DeclSpec::Alias { target }` (transparent, no type row of their own), consts as `DeclSpec::Const { ty, value: ConstValue }` (all value shapes; the f64-literal crossing rule is kept — crossable iff `ty` is `f64` AND the value is `ConstValue::Float` — derived by the reader from this row, never stored) |
| 23 | `CompileInputs { deps, closure, imports }`: `deps` = declared direct deps, `closure` = the reference closure over the reached owners (re-export/namespace/template/placed-key owners — the least fixpoint minus the direct `deps`), `imports` = resolved index; `BoundDep { graph_node, pkg, kind, data }`; the `PlaceCtx` read doors answer a foreign owner out of `deps ∪ closure`; `closure` is the least fixpoint over every key occurrence in the reached packages' compiled data (§Expected behaviour), computed from already-compiled data; declared-name binding uses `deps` only; capability checks read the consumer manifest; the compile's only view is still `CompileInputs` |
| 24 | every compile diagnostic is `OwnedDiag { pkg, diag }` — the `Diag` is born keyed by `PlaceCtx::diag`, its `file` the owner's module NAME key, stored once; `compile_pkgs` labels it with `DiagLabels` (from `PackageTable::label`) through `diag_file(label, key)`; a template-lowering diagnostic is owned by the template's package; `Linker::link` takes `DiagLabels`; `Program.name` is the root label; `ProgramGraph::of_manifests` takes a roots slice and `check_program` gates every loaded root |
| 25 | the Linker assigns program ids for types, interfaces, consts and bodies in that order before laying any row or descriptor; interface descriptors are built from keys; slots are package-local ordinals mapped by a per-package `Numbering.slots` to final slots assigned by final topological iface order; `DispatchRows` merge/dedup by key, first writer wins, conflicting filler rejected by key equality (no diagnostic), every final type gets a `None` default row; `Program::finish` owns D19 |
| 26 | `Template { decl: NodeKey, name: Name, params: Vec<GenericParamKey>, ir: TypedIr }`; `TypedIr::substitute` matches exact `(owner, param)` pairs; a specialization cycle is caught by an in-progress stack keyed by active declaration `NodeKey`, memoized in `specializations`; the same-key early return is uniform (a recursive generic function, a recursive field initializer); only a different-`type_args` recursion on the active declaration is refused; `templates` is the transitive closure of K6's four root sets — exported generic functions, every public bodied method of every declared struct (exported or not) whose owner or method is generic, every struct's initializer templates, and the generics an own body root may specialize |
| 27 | `Types::place` is an exhaustive match over `TypeKey` taking a `PlaceCtx { inputs, scope, types, names, pkg, owner, owner_module, body: Option<BodyKey>, hosts, build }` (package-level stages pass None; lowering/checking sets Some) and the node's span `at: ModuleFileSpan` (every place-time diagnostic records through `ctx.err(at, ..)`): `Fixed` → same id (non-optional boot rows only); `Opt(elem)` places `elem`, then answers `opt_row(elem)` when crossing or patches a shape row; shapes (`Array/Map/Tuple/Fn`) via `TypeComposing`; `Future(elem)` composes `TypeComposing::future(elem)`; `Decl` substitutes the owner's declaration at `type_args` — the one way, never a row of the owner's `types` (with intrinsic/linkage rules; `impls` iff the declaration's package == `ctx.owner`, else `crossable_impls`); `IfaceObj` lays row + descriptor via `place_iface` (reserve slot before signatures); `CaptureCell` answers from the compile's own table or is `PlaceError::NotPlaced` (no foreign re-lay); `Derived` resolves by its key; `Member` places its receiver, resolves the member (a method through `PlaceCtx::member`, a field through the receiver declaration's `FieldRow.ty` at the receiver's args) and places that type, answering its id (no row, no memo); `GenericParam` only inside substitution; memoized by key; owner lookup searches own scope then `deps ∪ closure` |
| 28 | **the structural-optional law**: an optional is one structural spelling, `Opt(Fixed(e))` for a boot `e`, and keys are canonical by construction — no canonicalizer exists (`TypeKey::canonical`/`IfaceKey::canonical` are not written) and no door rewrites a key; `Fixed` covers non-optional boot rows only; `Fixed(TY_OPT_*)` is never constructed and `Keys::record` checks it in debug builds (`debug_assert!` over `OPT_ROWS`; the `Fixed(TY_OPT_` grep is the release pin); `Types::new()` seeds `Keys` with both shapes — `Fixed(id) <-> id` for non-optional boot rows and `Opt(Fixed(e)) <-> opt_row(e)` for optional ones; `Types::key_of` is total; `opt_row` is placement, not canonicalization; `row_mut` writes no `Keys`; `Keys` is written at `intern_row`/`push_row`/`reserve_key` and erased by `unreserve_key`/`unreserve_iface` (reserve_key allocates the placeholder row and records both directions before children; place_* patch only reserved rows via row_mut; rollback drops the key entry and leaves the reserved row open at its stable index — no Vec removal); boot rows never enter through them |
| 29 | type/interface keys: `IfaceKey { Decl { decl, type_args } }` (generic trait descriptors are open `Decl`); `TypeKey::IfaceObj(IfaceKey)`; `IfaceEntry` descriptors are key-based (`IfaceDescKeys`) until the Linker maps them; `TypeKey::Future(Box<TypeKey>)` is the structural future cell (`TyKind::Future { elem }`); `CaptureCell` (capture cells)/`Derived` replace package-local synthetic rows; the key enums' variants are the one spelling |
| 30 | `BodyEntry { key: BodyKey, code: Option<FuncCode> }`; `Specialization { generic: NodeKey, type_args: Vec<TypeKey>, body: LocalBody }`; `Build` exposes `body_slot`/`define_body`; the old body sink `Build::place` is renamed so `place` names only the type crossing; `LocalFn` is `LocalBody` |


## Ground truth

Cited on `04e3741d`, the base. *(survey)* marks a citation first read by a
read-only survey pass; every one was re-read on the landed tree (first on
`31583f0e`, then on `04e3741d` after the refactors).

1. **The walk mints one table and one sink.** `graph/walk.rs:34-68`;
   `Types::new()` and `ProgramBuild::new()` at `:64-65` are the only
   production sites (*survey*).
2. **A compile borrows them.** `pkg/pipeline.rs:49-63`; `Build.program:
   &'r mut ProgramBuild` at `pkg/build.rs:51`; `lend_program` `:82-83`.
3. **The ask.** `graph/emit.rs:75-137` (`instantiate`), `:144-157` (`emit`),
   `:177-270` (`compile_body`), `:275-405` (`compile_body_inner`); the
   body-ask sites `foreign_generic.rs:205`, `foreign_struct.rs:373`,
   `trait_static.rs:452-453` and `:505`, `member.rs:79-82`, `mono.rs:260`;
   the type-ask sites `resolve/inst.rs:216`, `:264` — two; `Future<T>` is
   structural, `pkg/state/types.rs:766-780` (*survey* for the site list).
4. **The parked name world.** `CompiledPkg { pkg, scope, exports }`
   `graph/program.rs:42-46`; `take_compiled` `:159-171`.
5. **Why the interner is a parameter.** `pkg/state/mod.rs:262-263`: "two
   compiles intern at once during a nested emission".
6. **Keys today.** `filed.rs:52-58`; `pkg/state/mono.rs:63-67`;
   `pkg/state/mod.rs:91`, `:97`.
7. **Export rows carry program ids.** `crates/rut-ir/src/program/exports.rs:22-218`
   (*survey*); no reader outside `rut-compiler`/`rut-ir` (*survey*).
8. **Id carriers.** `Op::map_type_ids` `program/walk.rs:121-195` (13
   carriers); `Call.func`, `MakeClosure.func`; `CallI.slot` `ops/op.rs:289-298`;
   `Const.k`; `TyKind::IfaceObj.iface_id` `types/kind.rs:81-87`; the walk
   visits `TypeId`s only, `program/walk.rs:277-347` (*survey*).
9. **Boot rows are fixed.** `types/table.rs:7`, `types/boot.rs:51-58`,
   `pkg/state/mod.rs:196` (*survey*).
10. **`intern` is a scan keyed on `(name.id, inst, kind)`; `push` never
    dedups.** `types/table.rs:103-119` (*survey*).
11. **`finish`.** `graph/emit.rs:575-697` (declared-fill check `:632-675`,
    `unsettled_id` `:680`, `p.finish()` `:692`); `Program::finish`
    `program/finish.rs:18-64`; `unsettled_id` `program/walk.rs:354-362`
    (*survey* for rut-ir lines).
12. **Spans carry a package-local module index.** `program/code.rs:49-51`
    (*survey*), written at `pkg/body/code.rs:213-215`; no reader needs the
    package (§Measured M12).
13. **The generic check compiles into a scratch sink.**
    `pkg/generic_check.rs:147-257`; placeholder stubs `pkg/mono.rs:104-111`.
14. **The body compiler is fused.** `pkg/body/mod.rs:1-6`.
15. **Type-driven op selection.** the counts in §Current situation 6;
    `Types::mentions` `pkg/state/types.rs:289`.
16. **Collection today.** `graph/program.rs:93-117` (`ProgramGraph::collect`),
    `:191-336` (`Collector::collect_pkg`): import sites (`:211-286`), then
    the prelude (`:288-306`), then the dependencies named by re-export rows
    (`:308-329`); a package cycle is `:234-242` and `:294-302`. A declared
    dependency that nothing imports or re-exports is no longer a node.
17. **The landed vocabulary** (cited on `04e3741d`, the base).
    `ModuleSource { text, file }` (`mods/mod.rs:42`; its `file` is the module
    path, which Phase 7 renames `module_path`), `key_of` (`:142`; Phase 7
    renames it `name_of`), `resolve` (`:160`), `row_of_key`
    (`module_tree.rs:195`; → `row_of_stem`), rows sorted by that stem
    (`session/load.rs:211`), `Head { Dep, Own, Unresolved }`
    (`graph/program.rs:75`), `graph/imports.rs`. File import cycles
    are refused there — G7: `SpecEdge::Cycle` (`mods/edges.rs:129`), the message
    at `:392`, pinned at `crates/rut-driver/tests/specifiers.rs:429-480`.
18. **The book today.** `docs/src/reference/compiler.md:124-149`
    ("instantiation is emitted beside its owner");
    `compilation-model.md:41-45` ("Compilation is import-driven") and `:59-74`.
19. **Why the old link died.** `an-id-is-final-at-its-mint.md`: the units
    `:41-44`; 12 bits of scope `:278-279`; scope numbers are per-walk
    reach-order ordinals `:121-122`; rows carried and re-spelled at every
    crossing door `:167-171`, `:189-196`; "does this exist?" answered in
    three places `:258-267`; a second sameness vocabulary `:53-55`;
    declarations keyed by spelling `:67-72`; sameness decided at the end
    `:209`; seven link-time errors `:301-305`; the recipe it left
    `:1256-1257`.
20. **The gates that pin today's shape.** `capsule_gate.rs:19-35`
    (`CAPSULES[13]` on the Part I tip — 15 on `31583f0e`; A1 and A2 re-pin
    it), `:299-311` (`FN_COMPILER_FIELDS[9]` on the tip — 11 on `31583f0e`,
    including `emit`); `pkg_pipeline_gate.rs:288,302,400` (the `graph/emit.rs`
    exceptions); `stage_tree_gate.rs:40-53` (`PKG_FILES[11]`,
    `PKG_DIRS[5]`); the base's retired-spelling registry is deleted by this plan
    `public_face.rs:16-50` (33 names), `:84-113` (internal files);
    `word_gate.rs:27-49` and its retired-word list, deleted by this plan;
    `body_home_gate.rs:31-260` (`INVENTORY[55]`) (*survey*).
21. **Pins that move.** `compile_bytes.rs:347-412` (nine digests);
    `emit_instantiation.rs:183,212,262,380,428`;
    `final_id_falsifiers.rs:125,177,222`; `modules.rs:221-225`
    (*survey*).
22. **`GraphOutput` is spelled by field literal in 62 test files**
    (59 in `rut-driver`, 3 in `rut-compiler`) — its fields do not change
    (*survey*).
23. **rut-lsp reads `.graph.diags` and the module laws, never
    `.program`** (`feature/check.rs:256-268`) (*survey*).
24. **A stage's `Err` with no diagnostic is silent.**
    `pkg/pipeline.rs:81-84` turns it into empty exports; with
    `pkg/body/member.rs:79-82` this is the shape behind an observation made
    this session (a dependency's exported generic with a broken body let a
    program link with no diagnostics and no offer). K6 closes it: the
    template is typechecked by the owner and its diagnostics are the owner's.
25. **Body keys, node addresses, and the parked-stack async lane.** `FnKey`
    (`pkg/state/mono.rs:9-28`): `Free`, `Method`, `Lambda`, `AsyncBlock` — a
    node under its package — and `HostThunk(Name)`, keyed by its registration
    string, which keys a declared host row's thunk, an intrinsic native host
    row (`crates/rut-driver/builtin/src/reflect.rut`, `pkg/body/intrinsic/api.rs`), a
    host-async family's thunks (`asyncfn/host.rs:109-172`) and the four
    `__start`/`__yield`/`__take`/`__cancel` rows. `InstKey.args` is the
    substitution's types in the environment's order (`pkg/mono.rs:50-58`); a
    lambda's and an async block's `Inst` carries `env.subst()`
    (`body/closure.rs:115-145`, `asyncfn/block.rs:167-174`). Under the
    parked-stack law (`27d97577`) an async body is an ordinary function:
    `Op::MakeFuture`/`MakeFutureI` mint a cold future over the callee's body
    fid (`asyncfn/call.rs:1-48`), `Op::Await` parks the running task's call
    stack (`asyncfn/await.rs:1-20`), and a host async call emits `Call` to
    `__start` plus `Op::HostFuture { dst, cell, poll, take, cancel }`
    (`asyncfn/host.rs:52-173`). There is NO weave frame/checkpoint, mint
    registry, `AsyncRow`, `YieldSlot`, start wrapper, or `ensure_async_start`;
    `crates/rut-driver/builtin/src/launcher.rut` declares the seven launcher
    intrinsics (`launch`, `abort`, `sleep`, `race2`, `race_all`, `completer`,
    `resolve`) as package-private `export(pkg)` rows and
    `intrinsic/launcher.rs` lowers each to one `Op::CallNat`.
    `crates/rut-driver/builtin/src/async.rut` is the typed async surface over
    them (`LaunchedFutureHandle`, `launch_future`, `sleep`, `Either2`,
    `select2`, `select_all`, `Completer`, `completer`), re-exported from
    `builtin`'s root.
    `Future<T>` is the structural `TyKind::Future { elem }`
    (`pkg/state/composing.rs:35,104-106`; `pkg/state/types.rs:766-780,1692-1696`),
    not a generic struct/interface. `AnyHandle` is `{ kind, idx }` — "never a
    handle into the wrong arena" (`crates/rut-ast/src/ast/handle.rs:11-16`,
    `:199-202`). The registration string is `HostRow::full_name(pkg)`
    (`session/load.rs:117-118`) or derived from it: `rel_name` joins the
    module segments with `::` (`:81-92`), the segments come from
    `ModuleTree::segments` of the module's key (`host.rs:279`,
    `module_tree.rs:179-186`), and a host-async family appends
    `__start`/`__yield`/`__take`/`__cancel` (`asyncfn/host.rs:98-113`,
    `call/foreign.rs:53-57`). The host registers the same names
    (`crates/rut-vm/src/host/completer.rs:251-318`,
    `crates/rut-vm/src/engine/native/future.rs:1-30`). `host async function`
    is declared in nested modules (`pkgs/http/rut/src/stream/index.rut:14`);
    the `builtin` package declares 28 bodyless `intrinsic function` rows
    (`crates/rut-driver/builtin/src/reflect.rut:10-37`) and the launcher/codec rows
    (`crates/rut-driver/builtin/src/launcher.rut`, `:codec.rut`).
26. **The module tree, read for Phase 7.** `Node { key, record, reexports }`
    and `by_key` (`module_tree.rs:33-42`, `:70-76`); `add_row` lays or
    reuses a row by the stem (`:122-140`); `row_of_key` (`:195-197`); the
    re-export walks read `by_key` (`:244`, `:258`, `:277`). A repo-wide grep
    for `.key(`, `.segments(`, `.record(`, `.row_of_key(` and
    `ModuleEdges::key_of` answers 93 non-test sites: 74 under
    `crates/rut-compiler/src`, 19 under `crates/rut-lsp/src` (patterns:
    `.key(` 40/3, `.segments(` 6/0, `.record(` 19/2, `.row_of_key(` 1/8,
    `ModuleEdges::key_of` 8/6). Three are identity or order
    (`graph/program.rs:264`, `session/load.rs:211`, `session/files.rs:49`);
    some are dead by Phase 5 (`graph/emit.rs:478-479`, `pkg/bind.rs:840`,
    `pkg/exports.rs:114`, `:131`, `:148`, `:178`, `:1003`); the rest change
    by a rename at most (`.key(` and `.segments(` become `.name(` and
    `.name_segments(`). The `.record(` reads are 19 lines in 11 files under
    `crates/rut-compiler/src`, from `pkg/state/types.rs:1258` to
    `graph/walk.rs:408`. In the editor eight sites are lookups
    (`feature/completion/paths.rs:382`, `feature/hover/render.rs:465`,
    `resolve/exports.rs:183`, `resolve/mods.rs:137`, `:173`,
    `resolve/scope.rs:277`, `:614`, `resolve/walk.rs:133`) and the row → file
    door matches the stamp's name (`resolve/mods.rs:45-57`, `:129-142`,
    `:177-179`). Under `crates/*/tests` only
    `crates/rut-compiler/tests/module_tree_builder.rs` names a door (12
    sites).
    **The word** (read for the module path's one spelling). The landed code
    calls the file *record*: `Node.record` and `ModuleTree::record`
    (`module_tree.rs:37`, `:190-191`), `ModuleSource`'s doc
    (`mods/mod.rs:36-45`), `key_of`'s doc, "THE record → key law"
    (`:139-141`), the editor's `Stamp.record`
    (`crates/rut-lsp/src/world/mod.rs:99-101`), `own_records`
    (`resolve/mods.rs:378`), `record_of` (`resolve/scope.rs:212`); the pin is
    `tree.record(layout) == "layout.rut"` (`tests/module_tree_builder.rs:30`).
    It calls the STEM a path: `fn module_path(scope, m)` — "A module's export
    path — the segments as the exports spell them" (`pkg/exports.rs:920-927`,
    15 calls), `ns_module_path` (`pkg/bind.rs:1188`, `:831`), the editor's
    `Stamp.mod_path` — "the module key" (`world/mod.rs:102-104`) — and 15
    more lines under `crates/rut-lsp/src` (`load/prelude.rs:76-112`,
    `feature/check.rs:97-159`, `feature/analysis.rs:244`,
    `feature/completion/auto_import.rs:102`, `resolve/mods.rs:49-164`,
    `resolve/walk.rs:441`): 18 lines under `crates/rut-compiler/src`, 19
    under `crates/rut-lsp/src`. `ModuleSource.file` is built at 32 struct
    literals — 4 under `crates/*/src` (`mods/mod.rs:53`, `mods/edges.rs:365`,
    `rut-lsp/src/feature/check.rs:387`, `rut-driver/src/builtin.rs:154`), 27
    under `crates/*/tests` (24 in 20 files of `crates/rut-driver/tests/`,
    `crates/rut-compiler/tests/parsed_once.rs:24` and `identity_load.rs:15`,
    `crates/rut-cli/tests/member_values.rs:29`), and
    one workspace member under `examples/05-todolist-web/src/mount.rs:84` —
    and read at `session/load.rs:211`, `:213`, `:217`, `session/files.rs:49`,
    `rut-driver/src/builtin.rs:81`, `:84`, `rut-driver/src/program.rs:383`,
    `:431`, `rut-driver/src/pack/dir.rs:514`. In tests the stem is a
    path in four names and one binding (`crates/rut-driver/tests/mods.rs:411`,
    `:2122`, `:2246`, `crates/rut-lsp/tests/deps.rs:638`,
    `crates/rut-lsp/tests/common/mod.rs:948-952`); no stamp field there is
    spelled `record:` or `mod_path:`. The book says *record* for a file once
    — "A module's identity is its record's path under `src/`"
    (`docs/src/reference/modules-and-visibility.md:76-78`); AGENTS.md says it
    at `:205`, `:293`, `:375`, `:385`, `:604`, `:1010`, and its node law
    (`:205-208`) says "keyed by its record's stem".
27. **Who reads a type row's `name` and `inst`.** After the link the VM
    finds rows by `name.id` for three symbols only — `DisposalContext`
    (`crates/rut-vm/src/engine/disposal.rs:52`), `Value`
    (`host/reflect/value.rs:15`, `:52`), the two-field `Tuple`
    (`host/reflect/value.rs:19`, `host/ret.rs:116`) — and reads member
    names off the member (`host/reflect/type.rs:43`, `:107`). It spells a
    row's label through `Program::type_name`
    (`crates/rut-ir/src/program/mod.rs:67-71`) at fifteen sites — fourteen
    spell a trap or a host-boundary message: `host/ret.rs:86`, `:398`,
    `:421`, `:450`, `:514`; `host/convert.rs:106`, `:158`, `:165`;
    `engine/threaded/object.rs:417-418`; `engine/records.rs:148`;
    `engine/drive.rs:354`; `host/reflect/dispatch.rs:360-361` — and
    `host/reflect/type.rs:15` is the reflect door. The VM reads no `inst`
    (no `.inst` under `crates/rut-vm/src`), and neither does
    `Program::finish`
    (`crates/rut-ir/src/program/finish.rs`). Inside a compile `inst` is
    written at `pkg/resolve/inst.rs:329`, `:396` and read at
    `pkg/state/conformance.rs:110-111`, `pkg/state/types.rs:147`, `:300`,
    `:346`, `:1682`, `pkg/resolve/inst.rs:654`, `:665`, `:674`,
    `pkg/body/call/trait_static.rs:404-407`,
    `crates/rut-ir/src/program/walk.rs:104-105` and
    `crates/rut-ir/src/types/table.rs:105`. Two tests touch it:
    `crates/rut-driver/tests/emit_instantiation.rs:156-166` (reads
    `row.inst`) and `crates/rut-ir/tests/type_sites.rs:122-131` (plants an
    `inst`). A crossable row's label is rendered at seven sites
    (`pkg/state/composing.rs:111`, `:125`, `:145`, `:158`, `:185`,
    `:196-214`, `pkg/resolve/inst.rs:386-393`) and a pushed row's at its
    own (`pkg/state/types.rs:73-74`, `body/capture.rs:119-122`; `Future<T>` is
    the structural `TypeComposing::future` row at `pkg/state/composing.rs:104-110`).

28. **The export surface and declaration rows.** `ModuleExports` has seven
    vectors (`crates/rut-ir/src/program/exports.rs:244-271`), including
    `ExportedNamespace { name, origin, module, at, gated }` (`:269`) and
    rows with `gated: Option<&'static str>` and `linkage` (`:57`, `:60`,
    `:109`, `:112`, `:230`, `:279`). `ExportedMethod` carries `params`, `ret`,
    `fid`, `generics`, `marker` (`:159-180`). `ExportedGenericFn` carries
    both `module` (the exporting file's segments) and `decl_module` (the
    declaring module's segments in the owner, so a re-exported generic
    compiles in its declaration's module) (`:206-210`). `bind.rs` reads namespaces and
    edge rows (`pkg/bind.rs:791-889`, `:1127`, `:1216`); `pkg/exports.rs`
    lays re-export rows and namespace rows (`:818-853`), aliases
    (`:687-742`), and applies the f64-literal-only const crossing rule
    (`:959-992`; `pkg/bind.rs:82-85`). A struct's methods are
    `DataDecl.methods` (`pkg/scope/decls.rs:432`); `roots::templates` walks
    struct and method generics (`pkg/roots.rs:237-248`).
29. **The dispatch half of `Program`.** `Program` carries `vtables`,
    `disposal_impls`, `type_impls` and `iface_slots`
    (`crates/rut-ir/src/program/mod.rs:15-50`); there are NO `yield_slot` /
    `async_rows` tables or `AsyncRow` type under the parked-stack law.
    `ProgramBuild` owns `host_sigs` (`pkg/sink.rs:31-36`); `Program::finish`
    derives `type_repr`/`ref_regs`/`data_ref_fields`/`op_tags`
    (`program/finish.rs:18-64`). `Op::CallI { slot: u32 }`
    (`ops/op.rs:293-298`) holds one slot ordinal; `iface_slot` sums method
    counts over the current iface vector (`pkg/state/types.rs:1465-1476`).
    `TyKind::IfaceObj` embeds a local `iface_id` (`types/kind.rs:81-87`).
30. **The compile inputs and the import stage.** `CompileInputs` has
    `deps`, `origins` and `imports` (`crates/rut-compiler/src/graph/inputs.rs:43-55`);
    `BoundDep` has `exports`, `origin`, `node`, `records`, `kind` (`:21-39`).
    `resolve_imports` emits G1/G2/G4/G5 and the file-cycle refusal
    (`graph/walk.rs:166-188`, `:239-333`, `:393-421`, `:537-553`);
    `bound_dep_origins` computes the transitive closure (`graph/emit.rs:428-461`).
    `Diag` carries `span`, `msg`, `file: Option<String>` (`rut-ast/src/lexer/diag.rs:7-18`);
    `PkgFiles::diag` keys by the package's own module key
    (`session/files.rs:99-105`); `label_diags`/`diag_file` spell
    `label`/`label/<key>` for a child — the record's stem (`graph/walk.rs:717-740`); `render_diags`
    maps every loaded package's files by that spelling
    (`session/mod.rs:348-361`). `Program.name = table.label(root)`
    (`graph/emit.rs:609`).
31. **The host rows and engine natives.** `body/intrinsic/api.rs:48-169`
    carries nineteen entries — eight host-table rows (six StackTrace, two
    Weak), seven launcher and four codec/panic free rows; its
    `intrinsic_host_row` at `:181-190` mints the `HostThunk` row at `:190`. The
    builtin tree's `reflect_dispatch` and 27 siblings are declared
    `intrinsic function` rows, not host rows (`crates/rut-driver/builtin/src/reflect.rut:10-37`).
    A GENERIC host row is legal: `host.rs:234-250` prepends one `u32` per
    type parameter to the wire row, `call/foreign.rs:78-129` checks the count
    and emits one `Op::Const { TypeId }` per parameter ahead of the value
    arguments, only a `T` spelled in the value signature refuses
    (`host.rs:143-149`), and a generic host row used as a value refuses
    "is generic" (`tests/host_rows.rs:199-224`). A declared host row's thunk
    mint is `host.rs:382` and
    `body/call/path.rs:527`; `host async function` rows exist at
    `pkgs/http/rut/src/stream/index.rut:14`, `:16` and
    `pkgs/http/rut/src/net/index.rut:27`. The embedder's registration spelling
    is pinned by `docs/src/reference/embedding.md:100-121`,
    `crates/rut-driver/tests/host_mod_tree.rs:109`, `:118` and read by
    `crates/rut-vm/src/host/registry.rs:185`.
32. **The gates a phase owns.** `capsule_gate.rs:22` lists
    `graph/emit.rs` and panics on a missing file (`:274-277`);
    `public_face.rs:92`, `:108` lists `graph/emit.rs` and asserts the file
    exists; `word_gate.rs:55-69` `CLOSURE_HOMES` names
    `pkg/body/asyncfn/block.rs` and `pkg/body/opt/def_use.rs`;
    `stage_tree_gate.rs:63-69` lists `STATE_FILES` exactly,
    `:535` `exact_dir` checks `PKG_DIRS`, `:643` fails a state file naming `crate::graph`
    (`:95-105` `STATE_FORBIDDEN`). `stage_tree_gate.rs:40-53`/`:490-536`
    enumerate `PKG_FILES`/`PKG_DIRS` exactly.

---

## Contracts (binding across tasks and crates)

Every name below is defined here or is an existing type in the named
module (`Spec`, `ModuleId`, `TypeId`, `IdentId`, `Vis`, `FieldVis`,
`Linkage`, `Name` — `rut_ast::Name { ident, span }` at the scope doors,
`rut_ir::Name { id, text }` on data rows — `Diag`, `TyKind`, `FuncCode`, `IfaceDesc`,
`Bound`, `HostRows`, `TcResult`; `MintRows` is `MintedExports` renamed). The contracts are the canonical definition; method signatures are schematic declarations whose bodies live in the named module, and §Expected behaviour explains them. In compiler-internal modules every bare `pub` item or field shown below is `pub(crate)` in code (the `public_face` gate refuses bare `pub` there); only the root-face items named in default decision 11 and `ModuleTree`/`ModuleTreeBuilder`/`ModuleEdges`/`DoubledSpelling`/`ModuleSource` are `pub` re-exported at crate root.

```rust
// crates/rut-compiler/src/keyed/key.rs — identity (Phase 1)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct NodeId { pub kind: NodeKindId, pub idx: u32 }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct NodeKey { pub pkg: Spec, pub module: ModuleId, pub node: NodeId }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct GenericParamKey { pub owner: NodeKey, pub param: IdentId }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct ModuleRef { pub pkg: Spec, pub module: ModuleId } // Phase 5 (ExportTarget::Namespace, ImportTarget::Dep)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct NativeId(pub u32); // Phase 2, with keyed/native.rs — the recorder's CallTarget::Intrinsic and MemberKey.body are its first readers

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeKey {
    Fixed(TypeId),        // a NON-OPTIONAL boot row; optional boot rows are Opt(Fixed(e))
    Decl { decl: NodeKey, type_args: Vec<TypeKey> },
    GenericParam(GenericParamKey),
    Array(Box<TypeKey>),
    Opt(Box<TypeKey>),    // structural optional; ?i32 is Opt(Fixed(TY_I32)) — an optional boot row is never a Fixed key
    Map(Box<TypeKey>, Box<TypeKey>),
    Tuple(Vec<TypeKey>), Fn { params: Vec<TypeKey>, ret: Box<TypeKey> },
    Future(Box<TypeKey>), // TyKind::Future { elem }: the engine's structural future cell (parked-stack law)
    IfaceObj(IfaceKey),
    CaptureCell { body: BodyKey, binding: BindingId },
    Derived { source: Box<TypeKey>, iface: IfaceKey, concrete: Box<TypeKey> },
    Member { receiver: Box<TypeKey>, name: IdentId, access: MemberAccess }, // (Phase 2, with the recorder) the result type of a member access on an OPEN receiver: a projection key — Types::place resolves it on the placed receiver (declared member or the builtin ladder) and answers the member's placed type; it owns no row and no memo. A Member key used as a generic argument (`id(y)` with y a projection) is a legal key like any other — distinct until placement, deterministic, never canonicalized
}
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum MemberAccess { Field, Method { type_args: Vec<TypeKey> } }
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct BindingId(pub u32);
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum IfaceKey {
    Decl { decl: NodeKey, type_args: Vec<TypeKey> },
}
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
// Phase 1 lands `Node` (a capture cell keys it); Phase 2's recorder adds `EngineNative`, with
// `keyed/native.rs`; Phase 5's lowering adds the host-family parts
pub(crate) enum BodyKey {
    Node { node: NodeKey, type_args: Vec<TypeKey> },
    HostFamily { of: NodeKey, family: HostAsyncPart }, // a host async call's family parts (__start/__yield/__take/__cancel), keyed by the called row
    EngineNative(NativeId), // StackTrace/Weak host-backed intrinsic members
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum HostAsyncPart { Start, Yield, Take, Cancel }

impl TypeKey {
    // No canonicalizer: the variants are the one spelling. `Fixed` is a non-optional
    // boot row; optional boot rows are keyed Opt(Fixed(e)) — an optional boot row is
    // never a Fixed key; Keys::record checks it in debug builds (debug_assert! over OPT_ROWS).
    pub(crate) fn mentions_generic_param(&self) -> bool; // Phase 5, with Types::place: true for a top-level GenericParam leaf, and recursively when any child/Future/iface/body/Member(receiver or type_args) key leaf is GenericParam
}
impl IfaceKey {
    pub(crate) fn mentions_generic_param(&self) -> bool; // the open predicate: true when any `Decl.type_args` leaf mentions a GenericParam (recursively through TypeKey::mentions_generic_param)
}
// No `impl IfaceKey` constructor door: nothing rewrites a key anywhere in the crate.
// Phase-2 vocabulary: the recorder builds a `MemberKey` and lowering reads it in the same phase:
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BoundTarget { Iface(IfaceKey), Type(TypeKey), Union(Vec<TypeKey>) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoundRow { pub param: GenericParamKey, pub bound: BoundTarget }
// pkg/bind.rs — keyed binding records replacing the Exported* view (Phase 5)
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BoundExport {
    pub module: ModuleId, pub name: Name, pub vis: Vis,
    pub target: ExportTarget, pub gated: Option<CapabilityKey>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Bound {
    pub exports: Vec<BoundExport>,    // re-export rows / namespace rows / edge visibility / gated
    pub sites: HashSet<(ModuleId, IdentId)>, // bound import leaves (module, imported name); bind::deps fills, must_bind checks every legal import site is here
}
// snapshot consumes Bound::exports to lay surfaces (keyed rows; no Exported* type survives); must_bind reads Bound::sites.
// No `alias`: the base parses `as` aliases (ImportName.alias, crates/rut-ast/src/ast/item/import.rs:68-74) but
// binds none (graph/walk.rs:230,380 look the alias up as the IMPORTED name) — aliasing is out of scope and
// a re-export row carries its source name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberSig {
    pub generics: Vec<Name>, pub takes_self: bool, pub params: Vec<TypeKey>, pub ret: TypeKey,
    pub is_async: bool, pub marker: Option<Name>, pub requires: Vec<BoundRow>, pub vis: FieldVis,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MemberKey {
    pub owner: NodeKey, pub member: NodeKey, pub receiver: TypeKey,
    pub type_args: Vec<TypeKey>, pub sig: MemberSig, pub body: Option<BodyKey>,
} // PlaceCtx::member computes body: Some(EngineNative(id)) when the owner Method row has native: Some(id);
  // Some(Node { node: member, type_args: receiver_args ++ method_args }) for an inherent method; None for an interface method
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ConstValue { Int(i64), Float(u64), Bool(bool), Str(Box<str>), Type(TypeKey) } // Float = f64 bits; TypeKey canonical by construction
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlaceError { NotPlaced, OpenKey(TypeKey), Diagnostic } // Phase 5, with Types::place — no Cycle: the reserved-row memo ends every recursive shape

// keyed/label.rs — one label law and its trait (Phase 5: it lands with CompileLabels/GraphLabels, its only callers)
pub(crate) trait LabelNames {
    fn decl_name(&self, key: &NodeKey) -> Name;
    fn param_name(&self, owner: &NodeKey, param: IdentId) -> Name;
    fn boot_label(&self, id: TypeId) -> Name;
    fn iface_label(&self, key: &IfaceKey) -> Name;
    fn stored_label(&self, key: &TypeKey) -> Option<Name>; // CaptureCell/Derived carried label from Types/Graph TypeEntries
}
pub(crate) fn label(key: &TypeKey, stored: Option<&Name>, names: &dyn LabelNames) -> Name;
// recursive label(): a nested CaptureCell/Derived child in a shape/iface uses names.stored_label(child);
// a Member key before placement labels as its receiver's label (the base's placeholder label).

// crates/rut-compiler/src/pkg/label.rs — the compile-side context (Phase 5)
pub(crate) struct CompileLabels<'a, 'g> {
    pub scope: &'g PkgScope<'a>, pub inputs: &'g CompileInputs<'a>, pub stored: &'g [(TypeKey, Name)],
}
// PlaceCtx does not store labels; before mutating, place/body snapshot Types::stored_labels() and build a transient CompileLabels.
impl LabelNames for CompileLabels<'_, '_> { /* own scope + deps ∪ closure */ }

// crates/rut-compiler/src/link/label.rs — the Linker-side context (Phase 5)
pub(crate) struct GraphLabels<'a> { pub graph: &'a ProgramGraph<'a> }
impl LabelNames for GraphLabels<'_> { /* compiled data graph; boot rows from the IR */ }

// crates/rut-compiler/src/typed/ir.rs — the typed IR (rules T1–T4)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct LocalRef { pub up: u32, pub binding: BindingId }
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IrNode(pub u32);
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Mark(pub u32);
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParamBinding { pub binding: BindingId, pub ty: TypeKey } // a node's type is its row's key: the ONE type vocabulary
#[derive(Clone, Debug)]
pub(crate) struct TypedIr {
    pub params: Vec<ParamBinding>, pub bindings: Vec<BindingInfo>, pub ret: TypeKey,
    pub nodes: Vec<IrNodeData>, pub body: IrNode, pub spans: Vec<ModuleFileSpan>,
    pub pos: Vec<(u32, u32)>, // Phase 5 Part B only (the owner-resolved (line,col) a consumer's lowering reads); Phase 2's recorder fills `spans`, which the walk's Code::finish resolves through the files (pkg/body/code.rs:322-335)
} // no pkg: the owner of a body's IR is the declaration its BodyKey names, and PlaceCtx.owner carries the provenance
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BindingInfo { pub binding: BindingId, pub name: Name, pub ty: TypeKey } // `name` is read from Phase 3 on (cell labels `#cell@{name}@{binding}`); Phase 2's shadow takes the walk's cell rows and mints no label (no reverse interner)
#[derive(Clone, Debug)]
pub(crate) struct IrNodeData { pub kind: Kind, pub ty: TypeKey } // `IrNode(pub u32)` is the handle
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BuiltinOp { pub symbol: IdentId }
// graph/program.rs: pub(crate) struct CollectedPkg<'a> { pub pkg: &'a Pkg, pub deps: Vec<usize>, pub imports: Option<ImportIndex> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CallTarget {
    Free { decl: NodeKey, type_args: Vec<TypeKey> }, Method(MemberKey),
    FnValue { callee: IrNode, fn_ty: TypeKey }, Builtin(BuiltinOp),
    Interface { iface: IfaceKey, method: u16, method_name: IdentId },
    Intrinsic(NativeId), // every InlineLowered free row (launcher -> Op::CallNat; codec/panic -> inline); StackTrace/Weak members are Method(MemberKey) with EngineNative body
    Host { decl: NodeKey, type_args: Vec<TypeKey>, is_async: bool }, // a plain host call checks type_args against DeclFacts.type_params and prepends one Op::Const { TypeId } each; an is_async call ignores type_args (base call/foreign.rs:41-46)
    Open { bound: Option<BoundTarget>, method: IdentId, receiver: TypeKey,
           method_type_args: Vec<TypeKey> },
}
/// one variant per AST form the typecheck walk dispatches on (ExprRef and StmtRef separately);
/// the payload is the inventory table's "the node carries" columns.
#[derive(Clone, Debug)]
pub(crate) enum Kind { /* Block, Lit, Path, SelfExpr, Call, Method, Field, Index, Assert, Unary,
    Binary, Assign, Lambda, FStr, Record, Tuple, ArrayLit, ArrayRepeat, WhenExpr, IfExpr, Await,
    AsyncBlock, Typeid, Cast, ErrorExpr, Let, IfStmt, While, ForOf, ForC, Return, When, Break,
    Continue, ExprStmt, ErrorStmt — fields per the inventory table; Call/Method carry CallTarget; Lambda/AsyncBlock carry source node: NodeKey (for BodyKey::Node); Phase 2 records the child's `Inst` beside it, Phase 3 on the child's IR (`body_ir`) */ }
// There is no TypeExpr mirror: a node's type is the TypeKey of its row (K7, T1 — keyed from birth),
// possibly open (a GenericParam leaf) in a template. In Phase 5 lowering places every node/binding/
// param/ret key through Types::place BEFORE any D-decision (pkg/lower/place.rs).
impl TypedIr {
    /// (Phase 5 Part B, with templates::specialize — its only caller) GenericParamKey substitution
    /// over every TypeKey the IR holds: params/ret/bindings; node types; Kind payloads (Typeid,
    /// Record resolved fields, cast/index/binding types); CallTarget::Free/Host/Open type_args and
    /// receiver; MemberKey / MemberSig / BoundTarget; BodyKey type_args; Member's receiver and
    /// type_args; nested Lambda/AsyncBlock IR. Each exact `GenericParamKey` leaf becomes its
    /// argument. The arguments are always keys — a specialization is asked with concrete types —
    /// so the door is infallible.
    pub(crate) fn substitute(&self, params: &[GenericParamKey], type_args: &[TypeKey]) -> TypedIr;
}

// crates/rut-compiler/src/pkg/body/recorder.rs — the Recorder capsule
pub(crate) struct Recorder { /* ir, bindings, spans, pos, mark stack — private */ }
impl Recorder {
    pub(crate) fn new() -> Recorder;
    pub(crate) fn mark(&mut self) -> Mark;
    pub(crate) fn node(&mut self, kind: Kind, ty: TypeKey, mark: Mark, at: ModuleFileSpan) -> IrNode;
    pub(crate) fn bind(&mut self, binding: BindingId, name: Name, ty: TypeKey); // BindingInfo: the Local's { binding, name, ty }
    pub(crate) fn finish(self, params: Vec<ParamBinding>, ret: TypeKey, body: IrNode) -> TypedIr;
    // finish carries the recorded bindings/spans (Phase 2 fills `spans`; `pos` stays empty). Phase 5
    // Part B adds the `owner: &PkgScope<'_>` parameter with `pos`'s first reader: then finish resolves
    // each recorded ModuleFileSpan's (line,col) through the OWNER PkgScope into TypedIr.pos.
}

// crates/rut-compiler/src/keyed/data.rs — the compiled data (K18)
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct CapabilityKey(pub Box<str>);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub(crate) struct LocalTy(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub(crate) struct LocalBody(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub(crate) struct LocalIface(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub(crate) struct LocalConst(pub u32);
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub(crate) struct LocalSlot(pub u32);
pub(crate) struct ModuleRow { pub module_path: Box<str> }

pub(crate) struct ModuleSurface { pub module: ModuleId, pub exports: Vec<ExportRow> }
// the name is the plan's compiled-data row; rut-lsp's `resolve::exports::ExportRow`
// (`crates/rut-lsp/src/resolve/exports.rs:35`, pub(crate)) is an unrelated enum in another crate's private module
pub(crate) struct ExportRow {
    pub name: Name,
    pub vis: Vis,
    pub target: ExportTarget,
    pub gated: Option<CapabilityKey>,
}
// effective visibility = meet(declaration vis, every re-export edge vis); foreign binding requires Pub.
// snapshot copies `gated` from the resolved target row through every re-export/namespace chain; a const's
// crossability is DERIVED by the reader from the target's DeclSpec::Const (ty `f64` AND a
// `ConstValue::Float` value — never stored on the row);
// a foreign namespace walk admits only Pub rows, and a const row only when it is crossable; capability
// checks read the consumer manifest over deps ∪ closure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ExportTarget { Decl(NodeKey), Namespace(ModuleRef) }

pub(crate) struct DeclEntry {
    pub key: NodeKey, pub name: Name, pub vis: Vis,
    pub gated: Option<CapabilityKey>, pub kind: DeclSpec,
}
#[derive(Clone, Debug)]
pub(crate) enum AliasTarget { Type(TypeKey), Union(Vec<TypeKey>) }
pub(crate) enum DeclSpec {
    Struct { generics: Vec<Name>, linkage: Linkage, fields: Vec<FieldRow>,
             impls: Vec<IfaceKey>, crossable_impls: Vec<IfaceKey>,
             requires: Vec<BoundRow>, methods: Vec<NodeKey> },
    Enum { generics: Vec<Name>, members: Vec<(Name, i64)> },
    Interface { generics: Vec<Name>, base: IfaceBase, args: Vec<TypeKey>, methods: Vec<NodeKey> },
    Method { owner: NodeKey, takes_self: bool, vis: FieldVis, marker: Option<Name>,
             generics: Vec<Name>, params: Vec<TypeKey>, ret: TypeKey, is_async: bool,
             requires: Vec<BoundRow>, native: Option<NativeId> }, // Some(NativeId) only for genuine StackTrace/Weak intrinsic members — the owner declaration's Linkage::Intrinsic gates the NativeTable hit (a user type sharing the name ids gets no native); inherent bodies derive by key + type_args
    Function { generics: Vec<Name>, params: Vec<TypeKey>, ret: TypeKey,
               is_async: bool, linkage: Linkage, requires: Vec<BoundRow>,
               offer: bool }, // offer: true for an `offer function` — roots::published roots every one and record_offers lays the offer list from these rows (Build::decls()), not from a PkgScope list
    // a const's ONE type and value, fixed at `declare::all`: the annotation when present; else the
    // initializer decides — it is Lit(Int|Float|Str|Bool) or Unary(Neg, Lit(Float)) (exactly today's
    // load-time shapes, declare/gates.rs:155-169, const_lit_bits host.rs:404-428; a negated INT
    // const is refused today and stays refused) — the type honors the suffix (7u8 -> u8, 1.5f32 ->
    // f32, 9i64 -> i64; no suffix: i32 for an int, f64 for a float), else bool/str; the value is
    // the literal's ConstValue (a negation flips the Float sign; -inf included), fixed as a use
    // loads it: an f32-typed const's Float bits are narrowed once here (the base narrows at every
    // use, path.rs:506-514), an annotation disagreeing with the literal's kind keeps the literal's
    // ConstValue. CROSSABLE = ty is f64 AND value is ConstValue::Float (host.rs:404-428: an
    // annotated `const a: f64 = 1;` keeps Int and does not cross). Every own and foreign use reads
    // this one row.
    Const { ty: TypeKey, value: ConstValue },
    Alias { target: AliasTarget },
}
#[derive(Clone, Debug)]
pub(crate) struct FieldRow { pub key: NodeKey, pub name: Name, pub vis: FieldVis, pub is_const: bool, pub ty: TypeKey,
                             pub init: Option<NodeKey> } // key = the field's DECLARATION node; init = the initializer's expression node
// An initializer is a body of its struct: BodyKey::Node { node: the field's declaration node,
// type_args: the struct's } — a lambda in it keys its own node, never the initializer's. It is a
// template over the struct's GenericParamKeys that templates::typecheck makes for EVERY struct
// (Template { decl: the field's declaration NodeKey — node.kind == NodeKindId::FieldDecl names an
// initializer template — name: <struct>$init.<field>, params, ir }); it is never a bodies::run root.
// A literal that omits the field is a call to that body, specialized at the site by templates::specialize.
/// one laid type row (keyed; label stored only for CaptureCell/Derived; NO `open` field — open is derived as `key.mentions_generic_param()`): `Types` stores it
/// and `snapshot` copies the same `TypeEntry`s into `PkgCompiledData.types` — there is no second row type
pub(crate) struct TypeEntry {
    pub key: TypeKey, pub kind: TyKind, pub label: Option<Name>,
}
// Linker builds the program row as `rut_ir::RutType { name: label(key, stored, GraphLabels), kind }` (inst gone).
pub(crate) struct IfaceEntry { pub key: IfaceKey, pub desc: IfaceDescKeys } // open = key.mentions_generic_param()
#[derive(Clone, Debug)]
pub(crate) enum IfaceBase { Ident(IdentId) }
pub(crate) struct IfaceDescKeys {
    pub base: IfaceBase, pub args: Vec<TypeKey>, pub generics: usize, pub methods: Vec<IfaceMethodKeys>,
    // Linker: name = iface_label(key); base Ident(id);
    // params includes receiver as params[0] when takes_self; interface methods inherit interface visibility
}
pub(crate) struct IfaceMethodKeys {
    pub name: Name, pub takes_self: bool, pub is_async: bool, pub params: Vec<TypeKey>, pub ret: TypeKey,
}

/// `code: Some` = a body this package compiled; `None` = another package compiled the body with this key
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BodyEntry { pub key: BodyKey, pub code: Option<FuncCode> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Specialization { pub generic: NodeKey, pub type_args: Vec<TypeKey>, pub body: LocalBody }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum ConstKey { Module(NodeKey), Value(ConstValue) } // lowering's key: Module(decl) for a module const's use (one entry per module const), Value(v) for a literal (dedup by value); the two never collide
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PoolConst { pub key: ConstKey, pub value: ConstValue } // vector index is LocalConst
#[derive(Clone, Debug)]
pub(crate) struct Template { pub decl: NodeKey, pub name: Name, pub params: Vec<GenericParamKey>, pub ir: TypedIr }
// `name` is the resolved declaration Name captured at typecheck (no reverse interner read); shape_of uses it

pub(crate) struct DispatchRows {
    pub vtables: Vec<(LocalTy, LocalIface, Vec<(LocalSlot, LocalBody)>)>,
    pub disposals: Vec<(LocalTy, LocalBody)>,
    pub type_impls: Vec<(LocalTy, LocalIface)>,
}
// No open row ever enters DispatchRows (the base's record_impl rule, pkg/state/mod.rs:409-416): the guard
// sits at the recording sites — place_decl records impls only for a closed row (!key.mentions_generic_param()),
// a template's typecheck records none; the closed row a placing compile lays records them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HostRowRecord {
    pub key: BodyKey, pub decl: NodeKey, // a declared free row's key is Node { node: decl, type_args: [] }; a synthesized part's is HostFamily { of: decl, family }
    pub params: Vec<TypeKey>, pub ret: TypeKey, pub type_params: usize, // params = the WIRE signature (Fixed(TY_U32) x type_params, then the value params; the thunk's FuncCode.params); type_params: a GENERIC host row's count (legal — host.rs:234-250); 0 on every other record (is_async is not stored here: readers ask DeclFacts::is_async or HostRow.is_async)
}
// crates/rut-compiler/src/host.rs — HostRows (Phase 5 amended shape)
pub(crate) struct HostRowEntry {
    pub row: HostRow, pub module: ModuleId, pub leaf: IdentId,
    pub record: HostRowRecord,
} // every field is read: mint_rows (a free declaration's export row: record.decl is the target, row.is_pub the gate, module/leaf the row's name), snapshot (record), lowering (record.params/ret/type_params; the thunk's slot comes from `Build::body_slot(&body_key(decl))`, own or foreign — no fid is stored)
// The declared shape is ONE: every entry is a declared free row (a plain host row, a host async
// row — its base thunk; the family parts are synthesized records keyed HostFamily — or a
// `reflect_*` intrinsic declaration, which is unexported); `host::lay` defines each row's base
// thunk at BodyKey::Node { node: decl, type_args: [] } (generic or not) — `body_slot` answers
// that slot own or foreign. mint_rows lays an EXPORTED host declaration's own export row from
// the entry (an unexported `reflect_*` row lays none); snapshot reads record; lowering reads
// record.params/ret/type_params.
pub(crate) struct HostRows {
    /* declared own entries: Vec<HostRowEntry>; synth records: Vec<HostRowRecord> — private */
}
impl HostRows {
    pub(crate) fn records(&self) -> impl Iterator<Item = &HostRowRecord>; // declared entries then synthesized records
    pub(crate) fn entries(&self) -> &[HostRowEntry]; // declared own rows only (mint_rows reads these)
    pub(crate) fn push_synthesized(&mut self, record: HostRowRecord); // idempotent by record.key; Build::body_slot owns the body reservation
}
// A synthesized host-family row is just a HostRowRecord { key: HostFamily { of: declared host async
// row, family: HostAsyncPart::Start | .. }, decl: called_row,
// params/ret: the family part's wire TypeKeys (__start params->opaque; __yield opaque->i32; __take
// opaque->ret; __cancel opaque->nil), type_params: 0 (the value signature's shape — a host async
// call ignores type arguments, base call/foreign.rs:41-46) }; lowering renders registration
// from the key + owner data, defines the host-bound body at body_slot(key) via Build::define_body
// (FuncCode name+host rendered, params/ret mapped, code []), and pushes the record via
// HostRows::push_synthesized(record) — no HostRow/module/leaf metadata is needed. snapshot chains
// declared records + synthesized records into PkgCompiledData.host_rows.
// One record per declared free row (plain host, host async, reflect_*) and per synthesized
// host-family part. InlineLowered free rows (launcher family, codec/panic) are EXCLUDED from
// HostRows entirely (no entry, no record, no body — only NativeTable lookup and
// CallTarget::Intrinsic(id)); a StackTrace/Weak MEMBER is excluded too (no entry, no record — its
// body is the calling compile's, synthesized at the reference below and reached through
// MemberKey.body). `decl` is the declaring/called NodeKey for every record (including reflect_*
// and every host-async family part). A host-async family record keys
// HostFamily { of: decl, family: HostAsyncPart }; a generic host async row's DECLARED record is the
// WIRE signature with `type_params` its count (the base thunk `host::lay` defines), while its four
// synthesized family records are the VALUE signature with `type_params: 0`. A StackTrace/Weak member is keyed by its
// declaration row alone: DeclSpec::Method.native = Some(id) and PlaceCtx::member sets
// MemberKey.body = Some(EngineNative(id)); reflect_* free uses key Node { node, type_args: [] }.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NativeShape { SlotHost, Mint, MintFromArg, SlotDowncast, Free }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IntrinsicClass { HostBacked, InlineLowered }
// crates/rut-compiler/src/keyed/native.rs — the fixed compiler-intrinsic table (built once; lands in
// Phase 2 with NativeId, re-homed from pkg/body/intrinsic/api.rs's ENTRIES, which reads it)
pub(crate) struct NativeEntry {
    pub id: NativeId,
    pub owner: Option<IdentId>, // the well-known owner type's symbol (`sym::STACK_TRACE`, `sym::WEAK`); None for a free row
    pub name: IdentId,          // the well-known member/function symbol (`sym::CAPTURE`, `sym::NEW`, `sym::PANIC`, `sym::DECODE_UTF8_LOSSY`)
    pub host: &'static str,     // VM registration suffix under builtin:: ("capture_stacktrace", "weak_new"); "" for InlineLowered launcher/codec rows
    pub params: Vec<TypeKey>, pub ret: TypeKey, // (Phase 5, with the EngineNative body synthesis — their first reader) VM host-row wire signature (fixed boot keys: opaque/?opaque/prims; StackTrace methods include the opaque self slot; Weak::new (opaque)->opaque); declared signatures stay in DeclSpec::Method/DeclFacts
    pub shape: NativeShape, pub class: IntrinsicClass,
}
pub(crate) struct NativeTable { /* entries indexed by NativeId and by (owner, name) */ }
impl NativeTable {
    pub(crate) fn get() -> &'static NativeTable;
    pub(crate) fn lookup(&self, owner: Option<IdentId>, name: IdentId) -> Option<&NativeEntry>;
    pub(crate) fn entry(&self, id: NativeId) -> Option<&NativeEntry>;
}
// Every row is a well-known symbol — ids compare, labels only speak (the base table is keyed the same
// way, intrinsic/api.rs:44-52; a sym::* id is valid in every interner, so the table is 'static). The
// table names ONLY its rows: StackTrace/Weak members (HostBacked) and the launcher/codec free rows
// (InlineLowered — launch/abort/sleep/race2/race_all/completer/resolve lower to Op::CallNat;
// panic/encode_utf8/decode_utf8/decode_utf8_lossy expand inline). A `reflect_*` free row is NOT a
// table row: it is an ordinary declared `intrinsic function` (Linkage::Intrinsic is the lane key, as
// in base api.rs:420) — keyed Node { node, type_args: [] }, its registration
// `builtin::{decl name}` rendered by `registration` from the declaration's Name id. So a declared
// row's class is: a lookup hit answers the entry's class; a miss on an `intrinsic function`
// declaration is HostBacked. Call-target keying: reflect_* free rows record CallTarget::Free { decl,
// type_args: [] } to their Node host thunk; InlineLowered free rows record CallTarget::Intrinsic(id);
// StackTrace/Weak members are CallTarget::Method(MemberKey) with native Some(id) and
// MemberKey.body = Some(EngineNative(id)) — DeclSpec::Method.native alone makes every declared
// EngineNative call resolve to its NativeId without a second name table at lowering (a member
// has no HostRowRecord).
// reflect_* free rows record HostRowRecord { key: Node { node, type_args: [] }, decl: NodeKey, .. }
// and get FuncCode.host = Some("builtin::<decl name>"); codec/panic free rows are InlineLowered
// with no host string.
// The first calling compile's lowering synthesizes the EngineNative(id) body at the reference, exactly
// as it synthesizes a HostFamily part: `body_slot(key)`, then `define_body(key, FuncCode { name, host:
// Some(name), params, ret, code: [] })` with `name = registration(key)` (`builtin::{entry.host}`) and
// params/ret the wire keys of `entry = NativeTable::get().entry(id)` placed into the compile's table
// through Types::place; the Linker numbers it like any other body key and folds equal keys. A program
// that never calls StackTrace::capture()/Weak::new() ships no such body.

pub(crate) struct PkgCompiledData {
    pub spec: Spec,
    pub modules: Vec<ModuleRow>,
    pub surfaces: Vec<ModuleSurface>,   // dense: surfaces[m].module == ModuleId(m)
    pub decls: Vec<DeclEntry>, // own declarations; read by key through `decl(&NodeKey)` — no local decl id exists
    pub types: Vec<TypeEntry>,
    pub ifaces: Vec<IfaceEntry>,
    pub bodies: Vec<BodyEntry>,
    pub consts: Vec<PoolConst>,
    pub specializations: Vec<Specialization>,
    pub templates: Vec<Template>,
    pub offers: Vec<(Name, LocalBody)>,
    pub dispatch: DispatchRows,
    pub host_rows: Vec<HostRowRecord>,
}
impl PkgCompiledData {
    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&DeclEntry>;
    pub(crate) fn type_entry(&self, key: &TypeKey) -> Option<&TypeEntry>;
    pub(crate) fn iface(&self, key: &IfaceKey) -> Option<&IfaceEntry>;
    pub(crate) fn template(&self, decl: &NodeKey) -> Option<&Template>;
    pub(crate) fn body(&self, key: &BodyKey) -> Option<LocalBody>;
    pub(crate) fn surface(&self, module: ModuleId) -> &[ExportRow];
    pub(crate) fn module_path(&self, module: ModuleId) -> &str;
    pub(crate) fn registration(&self, key: &BodyKey) -> Option<Box<str>>;
    pub(crate) fn body_key_of(&self, decl: &NodeKey) -> BodyKey;
    // body_key_of (total; read by PlaceCtx::body_key's foreign branch): a StackTrace/Weak member declaration (its DeclSpec::Method.native is
    // Some(id)) answers EngineNative(id); every other declaration answers
    // Node { node: decl, type_args: [] } — exactly a host row's or a reflect_* row's base-thunk
    // key; no record is consulted. async functions are ordinary bodies under the parked-stack
    // law, and host async calls synthesize their four HostFamily thunks directly rather than
    // targeting a single body key.
}
impl BodyEntry { pub(crate) fn key(&self) -> &BodyKey }
impl Template { pub(crate) fn method_params(struct_key: NodeKey, struct_generics: &[Name],
                                          method: &DeclEntry) -> Vec<GenericParamKey>; } // templates::typecheck calls it for a method template's params (struct params ++ method params, matching BodyKey type_args)

// pkg/state/keys.rs — the Keys capsule: `by_id` + `record` land in Phase 1, `by_key` + `lookup` in
// Phase 2 Part B (the shadow lowering turns a recorded key into the table's row through lookup_key);
// the place/PlaceCtx block below lives in pkg/lower/place.rs (non-state); PlaceError is keyed/key.rs
pub(crate) struct Keys { /* TypeId <-> TypeKey, both directions; boot-seeded: Fixed for non-optional boot rows,
                           Opt(Fixed(e)) for optional boot rows — private */ }
impl Keys {
    pub(crate) fn lookup(&self, key: &TypeKey) -> Option<TypeId>; // Phase 1: a linear scan over `by_id` (the row doors' reuse-by-key); from Phase 2 Part B on it answers from the `by_key` map
    pub(crate) fn record(&mut self, ty: TypeId, key: TypeKey);
    // debug_assert!: a Fixed key's id is never an optional boot row
    // (!OPT_ROWS.contains(&id) — opt_row answers the row OF `?elem`; it does not
    // test whether an id is optional); optional boot rows are recorded as Opt(Fixed(e)).
}
impl Types {
    pub(crate) fn rows(&self) -> &[TypeEntry]; // snapshot's read door (`PkgCompiledData.types`)
    pub(crate) fn iface_rows(&self) -> &[IfaceEntry]; // snapshot's read door (`PkgCompiledData.ifaces`)
    pub(crate) fn key_of(&self, ty: TypeId) -> TypeKey; // total: non-optional boot row -> Fixed(id); optional boot row -> Opt(Fixed(e)); never a Fixed key on an optional row
    pub(crate) fn stored_labels(&self) -> Vec<(TypeKey, Name)>;
    pub(crate) fn stored_label(&self, ty: TypeId) -> Option<&Name>; // a CaptureCell/Derived row's stored label; None on every other row
    pub(crate) fn shadow_copy(&self) -> Types; // Phase 2 shadow scratch snapshot only; deleted with the shadow in Phase 3
    pub(crate) fn intern_row(&mut self, kind: TyKind, key: TypeKey, label: Option<Name>) -> TypeId; // Phase 5's shape: reuse by key (`Keys::lookup`), label `Some` only on CaptureCell/Derived. Through Phase 4 the base's `RutType` payload rides beside the key: `intern_row(kind, key, inst, name)` / `push_row(kind, key, inst, name)` (inst's readers live till Phase 5), reuse by KEY over `Keys::by_id` (linear; `by_key` from Phase 2 Part B), never the base's `(name.id, inst, kind)` scan
    pub(crate) fn push_row(&mut self, kind: TyKind, key: TypeKey, label: Option<Name>) -> TypeId; // the fresh-row door (param_rows' one caller); same Phase-4 payload shape
    pub(crate) fn derived(ctx: &mut PlaceCtx<'_, '_>, source: &TypeKey, iface: &IfaceKey,
                          concrete: &TypeKey, reserved: TypeId, at: ModuleFileSpan) -> Result<(), PlaceError>; // patches reserved + stores source label, memo by (source, iface, concrete)
    pub(crate) fn lookup_key(&self, key: &TypeKey) -> Option<TypeId>; // Phase 2 Part B
    pub(crate) fn reserve_key(&mut self, key: &TypeKey) -> TypeId; // Phase 5, with Types::place: placeholder row reserved before children; row_mut patches it
    pub(crate) fn unreserve_key(&mut self, key: &TypeKey); // rollback on any PlaceError: drop the key's Keys entry only; the reserved row stays at its stable index (no `open` flag: open is the key's predicate; the row never ships — a PlaceError stops the pipeline before snapshot)
    pub(crate) fn unreserve_iface(&mut self, key: &IfaceKey); // same rollback for a reserved iface descriptor row
    pub(crate) fn place(ctx: &mut PlaceCtx<'_, '_>, key: &TypeKey, at: ModuleFileSpan) -> Result<TypeId, PlaceError> {
        // `key` is canonical by construction; nothing rewrites it here; `at` is the node's span —
        // every place-time diagnostic records through ctx.err(at, ..) and returns Diagnostic
        if key.mentions_generic_param() { return Err(PlaceError::OpenKey(key.clone())); }
        if let TypeKey::Fixed(id) = key { return Ok(*id); } // non-optional boot row only
        if let Some(id) = ctx.types.lookup_key(key) { return Ok(id); }
        if let TypeKey::Member { receiver, name, access } = key {
            return place_member(ctx, receiver, name, access, at); // projection: no row of its own, no memo
        }
        let reserved = ctx.types.reserve_key(key);
        let placed: Result<(), PlaceError> = match key {
            TypeKey::Decl { decl, type_args } => place_decl(ctx, decl, type_args, &key, reserved, at), // substitute the owner's declaration at type_args — the one way
            TypeKey::Array(_) | TypeKey::Opt(_) | TypeKey::Map(_, _)
            | TypeKey::Tuple(_) | TypeKey::Fn { .. } | TypeKey::Future(_) => place_shape(ctx, &key, reserved, at), // TypeComposing over placed children (Future via TypeComposing::future)
            TypeKey::IfaceObj(iface) => place_iface_obj(ctx, iface, &key, reserved, at), // row + descriptor via place_iface
            TypeKey::CaptureCell { .. } => Err(PlaceError::NotPlaced), // a cell is minted only by its own body's lowering; no foreign re-lay
            TypeKey::Derived { source, iface, concrete } => Types::derived(ctx, source, iface, concrete, reserved, at),
            TypeKey::Fixed(_) => unreachable!("handled by the early Fixed return"),
            TypeKey::Member { .. } => unreachable!("handled by the early Member projection return"),
            TypeKey::GenericParam(_) => Err(PlaceError::OpenKey(key.clone())), // unreachable after the early check; a GenericParam is placed only by substitution
        };
        if placed.is_err() {
            ctx.types.unreserve_key(&key);
        }
        placed?;
        Ok(reserved)
    }
    pub(crate) fn place_iface(ctx: &mut PlaceCtx<'_, '_>, key: &IfaceKey, at: ModuleFileSpan) -> Result<u32, PlaceError>;
    // place_iface reserves its local iface row and memo key before mapping method keys; on Err it
    // calls ctx.types.unreserve_iface(key) before returning; the reserved row stays at its index (unshipped)
}
pub(crate) fn place_member(ctx: &mut PlaceCtx<'_, '_>, receiver: &TypeKey, name: IdentId,
                           access: &MemberAccess, at: ModuleFileSpan) -> Result<TypeId, PlaceError>;
// the projection arm: places `receiver`, asks PlaceCtx::member_ty(recv_ty, name, access) — the one
// key-level member-result door: a declared owner answers its substituted MemberKey.sig.ret (Method)
// or FieldRow.ty (Field); a BUILTIN receiver (a primitive, str, bytes, [T], Map, tuple, Future — no
// declaration row) answers the D9 builtin member ladder's result key from the receiver's placed
// TyKind (len -> Fixed(i32); str.slice -> Fixed(str); [T].slice -> the receiver key; Map.get ->
// Opt(V); f64.sqrt -> Fixed(f64); ... — the same ladder lowering's builtin member lowering uses).
// `None` (the member exists on neither) records `ctx.err(at, "`{ty}` has no method `{name}`" / "`{ty}`
// has no field `{name}`" — the base texts, pkg/body/call/method.rs:445, call/field.rs:90-114)` and
// returns PlaceError::Diagnostic. Places the answered key and answers its id (no row, no memo).
pub(crate) fn place_decl(ctx: &mut PlaceCtx<'_, '_>, decl: &NodeKey, type_args: &[TypeKey],
                         key: &TypeKey, reserved: TypeId, at: ModuleFileSpan) -> Result<(), PlaceError>;
// place_decl substitutes the owner's declaration — DeclSpec::Struct/Enum/Interface with its method rows,
// impls and requires, own or foreign, read through ctx.decl — at `type_args`, places every resulting
// key and patches `reserved` via row_mut: the fields' types, the impls (owner-relative: the placed
// declaration's package == ctx.owner lays `impls` and records those pairs; else `crossable_impls` only —
// place_decl's foreign branch is crossable_impls' reader) and the requires, never an initializer. It never looks for a row in the owner's `types`, and no owner-local TypeId/LocalIface ever
// enters the consumer's table. Every place_* helper fills `reserved` and returns Result<(), PlaceError>.
pub(crate) fn place_shape(ctx: &mut PlaceCtx<'_, '_>, key: &TypeKey, reserved: TypeId, at: ModuleFileSpan) -> Result<(), PlaceError>;
pub(crate) fn place_iface_obj(ctx: &mut PlaceCtx<'_, '_>, iface: &IfaceKey, key: &TypeKey, reserved: TypeId, at: ModuleFileSpan) -> Result<(), PlaceError>;
// place_shape handles Future via TypeComposing::future(elem) over its placed
// child, and Opt by placing the child and patching the reserved row (`reserved`
// IS the Opt row); a pre-seeded `Opt(Fixed(e))` key is answered by the
// `lookup_key` early return and never reaches place_shape.
// pkg/lower/place.rs — the crossing context (Phase 5): an OPEN handle every stage constructs by
// reborrowing its borrows (as FnCompiler is) — not a capsule; its diagnostic doors take the site `at`
pub(crate) struct PlaceCtx<'a, 'g> { // 'a = data lifetime (Build/CompileInputs/PkgScope); 'g = the short borrow
    pub inputs: &'g CompileInputs<'a>, pub scope: &'g PkgScope<'a>,
    pub types: &'g mut Types, pub names: &'g mut Interner,
    pub pkg: Spec, pub owner: Spec, pub owner_module: ModuleId, pub body: Option<BodyKey>, // the body being lowered (None in a package-level stage); the `body_key` DOOR below answers a declaration's key. `owner`/`owner_module` are the body's declaration's package and module — `lower::body` sets both from the key's declaration NodeKey (own body: ctx.pkg + the decl's module; a specialization: tpl.decl.pkg + tpl.decl.module) and restores them on exit
    pub hosts: &'g mut HostRows, // host::lay's returned rows, plus the synthesized family records a lowering pushes
    pub build: &'g mut Build<'a>,
}
impl PlaceCtx<'_, '_> {
    // THE read doors — one door per question; each branches inside on `key.pkg == ctx.pkg`
    // (own `Build::decl`/template table, else `inputs` over deps ∪ closure through the
    // owner's PkgCompiledData doors). No `own_*` twin and no CompileInputs twin exists.
    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&DeclEntry>;
    pub(crate) fn template(&self, key: &NodeKey) -> Option<&Template>;
    pub(crate) fn decl_facts(&self, key: &NodeKey) -> Option<DeclFacts>;
    pub(crate) fn registration(&self, key: &BodyKey) -> Option<Box<str>>;
    pub(crate) fn body_key(&self, decl: &NodeKey) -> BodyKey;
    // body_key (total): a StackTrace/Weak member declaration (its DeclSpec::Method.native is
    // Some(id)) answers EngineNative(id); every other declaration answers
    // Node { node: decl, type_args: [] } — exactly a host row's or a reflect_* row's base-thunk
    // key; no record is consulted. Synthesized family parts share a called row's decl and are
    // never the answer.
    pub(crate) fn member(&mut self, ty: TypeId, name: IdentId, method_args: &[TypeKey]) -> Option<MemberKey>;
    // member() is the one declared-member lookup crossing: visibility relative to (ctx.owner, ctx.owner_module) —
    // `public` everywhere, `public(pkg)` within ctx.owner, unannotated only within the member's own module
    // (ctx.owner_module); Types::place and lowering call it.
    pub(crate) fn member_ty(&self, recv: TypeId, name: IdentId, access: &MemberAccess) -> Option<TypeKey>;
    // member_ty is the one key-level member-result door: a declared owner answers the substituted
    // MemberKey.sig.ret (Method) or FieldRow.ty (Field); a builtin receiver answers the D9 builtin
    // member ladder's result key from the receiver's placed TyKind (as lowering's builtin member
    // lowering does, pkg/body/call/builtin.rs); place_member and lowering's open-target resolution call it.
    pub(crate) fn diag(&self, at: ModuleFileSpan, msg: impl Into<String>) -> Diag;
    // diag: a Diag born keyed — diag.file is the owner's module NAME key (the raw module file key
    // PkgFiles::diag spells today). at.file is owner-relative, so the owner branch lives here alone:
    // own package through ctx.scope's module tree, another owner through the module-key door —
    // `row.module_path`'s file key (Phase 7 names the law `name_of`) — inside the door, the NAME key,
    // never the file path.
    pub(crate) fn err(&mut self, at: ModuleFileSpan, msg: impl Into<String>);
    // err: ctx.build.err(ctx.owner, ctx.diag(at, msg)) — every diagnostic a lowering or crossing records.
    pub(crate) fn ty_name(&self, ty: TypeId) -> Name;
    // ty_name: label(&types.key_of(ty), types.stored_label(ty), &CompileLabels { scope, inputs,
    // stored: types.stored_labels() }) — the compile-side label door that replaces Types::name (K18).
}
// Phase 5 additions to pkg/lower/place.rs (these compile once PlaceCtx exists; PlaceError is keyed/key.rs, landed in this phase):
impl PlaceError {
    pub(crate) fn record(self, ctx: &mut PlaceCtx<'_, '_>, at: ModuleFileSpan) -> TcResult<()>;
}
// the one PlaceError -> TcResult conversion: `NotPlaced`/`OpenKey` record their own diagnostic at
// `at`; `Diagnostic` records nothing (the diag it wraps was already recorded); then Err(()) —
// every PlaceError crossing into a TcResult goes through this door, no silent `?`.
// a node's TypeKey becomes a TypeId of the table in hand through Types::place(.., at); the member half
// of an open CallTarget resolves through PlaceCtx::member (declared) or PlaceCtx::member_ty (declared or
// builtin) — no second resolve door exists

// pkg/lower/mod.rs — the Lowerer capsule and `body` (the FINAL shape, Phase 5's: `PlaceCtx` is that phase's; Phase 2 Part B lands the same capsule over the walk's own borrows — scope, types, names, build — and the member records come from keyed/key.rs)
pub(crate) struct FuncShape { pub name: Name, pub params: Vec<TypeKey>, pub ret: TypeKey, pub n_captures: usize }
pub(crate) struct Lowerer<'a, 'b, 'g> {
    ctx: &'g mut PlaceCtx<'a, 'b>, // sole owner of inputs/scope/types/names/build and owner provenance (ctx.owner)
    /* Code, the frame, the loop stack — private */
}
impl Lowerer<'_, '_, '_> {
    // a member question goes straight to ctx.member (visibility relative to ctx.owner, the template
    // owner): the Lowerer adds no door of its own
// Typecheck in the owner records resolved field indices and every effective record field; a
// literal's omitted field with an initializer is a call to the initializer body, specialized at the
// site; lowering does not re-check field/literal visibility against the consumer scope.
}
pub(crate) fn body(ctx: &mut PlaceCtx<'_, '_>, key: BodyKey, ir: &TypedIr, shape: FuncShape) -> TcResult<LocalBody>; // saves and sets ctx.body = Some(key), ctx.owner and ctx.owner_module from key's declaration NodeKey, restores all three on return (a nested child's lowering inside it pushes its own the same way); defines via ctx.build.define_body(key, ..)
    // owner provenance in `ctx` (PlaceCtx.owner/owner_module); template `pos` already owner-resolved

// crates/rut-compiler/src/pkg/typecheck.rs — own-body typecheck stage (Phase 5; new file, pkg stage-tree list)
pub(crate) fn own(ctx: &mut PlaceCtx<'_, '_>) -> TcResult<()>;
// own(ctx) records every own body root's TypedIr into Build::body_ir (through put_body_ir).
// It walks EVERY own root in order with continue-on-failure (keeps each root's diagnostics, returns Err(()) only after all roots), matching bodies::run.
// templates::typecheck then scans Build::body_ir_entries() (plus exported generic roots and every
// struct's initializer bodies) for the template closure.

// crates/rut-compiler/src/pkg/templates.rs — templates (Phase 5, before bodies)
pub(crate) fn typecheck(ctx: &mut PlaceCtx<'_, '_>) -> TcResult<Vec<Template>>;
    // records the transitive closure of every template the package can specialize (K6's four root sets, the declared-fill edge and their closure)
pub(crate) fn shape_of(ctx: &PlaceCtx<'_, '_>, tpl: &Template, type_args: &[TypeKey]) -> FuncShape; // uses tpl.name + the args labelled through ty_name/CompileLabels (no reverse interner read)
pub(crate) fn enumerate_closed_unions(ctx: &mut PlaceCtx<'_, '_>, ...) -> TcResult<()>; // moved from generic_check.rs
pub(crate) fn specialize(ctx: &mut PlaceCtx<'_, '_>, tpl: &Template, type_args: &[TypeKey],
                         at: ModuleFileSpan) -> TcResult<LocalBody>;
    // memoizes in specializations: first check find_specialization(&tpl.decl, type_args) and return
    // its reserved LocalBody on a same-key hit (self-recursive generic bodies terminate); otherwise
    // enter_cycle (a different-args recursion trips), then body_slot(key) + record_specialization
    // BEFORE lowering, then substitute/lower; a lowering Err calls undo_specialization before returning.

// crates/rut-compiler/src/pkg/data.rs — the compile's read half (Phase 5)
pub(crate) struct SnapshotInputs<'a> {
    pub scope: &'a PkgScope<'a>, pub types: &'a Types, pub build: &'a Build<'a>,
    pub minted: &'a MintRows, pub bound: &'a Bound, pub hosts: &'a HostRows,
    pub inputs: &'a CompileInputs<'a>,
} // templates, specializations, bodies and consts are read from Build's doors — never carried twice
pub(crate) fn snapshot(pkg: &Pkg, args: SnapshotInputs<'_>) -> PkgCompiledData;

// crates/rut-compiler/src/pkg/pipeline.rs — the one schedule (Phase 5)
pub(crate) struct MintRows { pub surfaces: Vec<ModuleSurface> } // own export rows, one per exported declaration (inherent/generic/host/intrinsic included), dense in module order; no async start wrappers
pub(crate) struct RunOut { pub hosts: HostRows, pub bound: Bound, pub minted: MintRows } // the code, templates and specializations stay in Build, read through its doors
pub(crate) fn compile<'g>(pkg: &Pkg, inputs: CompileInputs<'g>, names: &mut Interner)
    -> Result<PkgCompiledData, Vec<OwnedDiag>>;
fn run(names: &mut Interner, inputs: &CompileInputs<'_>, scope: &mut PkgScope<'_>,
       types: &mut Types, build: &mut Build<'_>) -> TcResult<RunOut>;
// stages in this order (phase 5): host::lay -> bind::deps -> bind::must_bind -> declare::all ->
// typecheck::own -> templates::typecheck (exports + initializer bodies + own-body targets) -> bodies::run(published) ->
// mono::build_vtables(1) -> mono::disposal_impls -> build.record_offers ->
// exports::mint_rows -> bodies::run(private) -> closed_unions (specializes each enumerated
// instantiation through templates::specialize; there is no queue and no mono::drain — a specialization is
// lowered where it is asked) -> mono::build_vtables(2) (the LAST body-producing stage precedes the last
// fill pass, as today's nested emissions run build_vtables right after a row or body is born); run answers
// RunOut; compile calls data::snapshot(pkg, SnapshotInputs { .. })
// crates/rut-compiler/src/host.rs: fn lay(pkg: &Pkg, names: &mut Interner, types: &mut Types, build: &mut Build) -> TcResult<HostRows>;
// pkg/bind.rs: fn deps(inputs: &CompileInputs<'_>, names: &mut Interner, scope: &mut PkgScope<'_>,
                        types: &mut Types, build: &mut Build, hosts: &mut HostRows) -> TcResult<Bound>;
// pkg/bind.rs: fn must_bind(scope: &PkgScope<'_>, bound: &Bound, build: &mut Build) -> TcResult<()>;
// the remaining stage signatures are today's with `emit`/`program` removed, `inputs` added
// where a stage reads another package, and `hosts: &mut HostRows` added to every stage that builds a
// PlaceCtx (run binds `let mut hosts = host::lay(...)?;` first and lends `&mut hosts` to all of them):
// declare::all(pkg, names, inputs, scope, types, build, hosts),
// bodies::run(scope, names, inputs, types, build, hosts, roots),
// mono::build_vtables(scope, names, inputs, types, build, hosts),  // each pass reads the compile's own pairs (build.dispatch().type_impls) and fills every pair not yet filled (idempotent by key) — no shared delta and no mark
// mono::disposal_impls(scope, types, build, hosts),
// exports::mint_rows(pkg, names, inputs, scope, types, build, hosts) -> MintRows,
// roots::published/private(scope, names, inputs, types, build, hosts),
// PlaceCtx.hosts is mutable so lowering registers synthesized family parts via HostRows::push_synthesized;
// data::snapshot(pkg, SnapshotInputs { .. }); pipeline-built PlaceCtxs (templates,
// typecheck::own, closed_unions) also carry `hosts = &hosts`.
pub(crate) struct Build<'a> {
    pkg: &'a Pkg,
    cycle_stack: std::rc::Rc<std::cell::RefCell<Vec<NodeKey>>>, // empty in over(); shared with CycleGuard
    /* code, offers, diagnostics, body slots, template table — private */
}
impl Build<'_> {
    pub(crate) fn over(pkg: &Pkg) -> Build<'_>;
    /* the Phase-2 scratch sink is a clone of the live body/const/slot numbering (Phase 2's `shadow_copy` of the base sink, not diagnostics) lent to `Build::over(pkg, &mut scratch)` — the base's Build borrows its sink (pkg/build.rs:51), so there is no `Build::shadow_copy`; both Phase-2-only doors die with the shadow */
    pub(crate) fn body_slot(&mut self, key: BodyKey) -> LocalBody;
    pub(crate) fn define_body(&mut self, key: BodyKey, code: FuncCode) -> LocalBody;
    pub(crate) fn body_of(&self, key: &BodyKey) -> Option<LocalBody>; // Phase 5's shape (through Phase 4 the base's `body_of` keyed by its instantiation key stands, indexing decl-bearing keys only — a nested body is found by `fid_of(&Inst)`); the slot body_slot reserved / define_body defined, with or without code; a nested body met again returns it
    pub(crate) fn err(&mut self, pkg: Spec, diag: Diag); // pushes OwnedDiag { pkg, diag }; the Diag is born keyed (PlaceCtx::diag, or PkgFiles::diag for the own package)
    pub(crate) fn diags(&self) -> &[OwnedDiag]; // stop_on_diags reads without draining
    pub(crate) fn take_diags(&mut self) -> Vec<OwnedDiag>;
    pub(crate) fn put_decls(&mut self, decls: Vec<DeclEntry>); // declare::all's answer: the compile's own DeclEntry rows, keyed by NodeKey
    pub(crate) fn decls(&self) -> &[DeclEntry]; // snapshot reads them into PkgCompiledData.decls
    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&DeclEntry>; // the own-row read door (PlaceCtx::decl's own branch)
    pub(crate) fn record_offers(&mut self, offers: Vec<(Name, LocalBody)>);
    pub(crate) fn offers_table(&self) -> Vec<(Name, LocalBody)>;
    pub(crate) fn record_impl(&mut self, ty: LocalTy, iface: LocalIface); // Build owns the compile's DispatchRows: place_decl records the declared pairs, build_vtables fills the vtables, disposal_impls the disposals
    pub(crate) fn fill_vtable(&mut self, ty: LocalTy, iface: LocalIface, slot: LocalSlot, body: LocalBody);
    pub(crate) fn set_disposal(&mut self, ty: LocalTy, body: LocalBody);
    pub(crate) fn dispatch(&self) -> &DispatchRows; // snapshot reads it here (the base's record_impl/fill_vtable/set_disposal names)
    pub(crate) fn specializations(&self) -> &[Specialization];
    pub(crate) fn find_specialization(&self, generic: &NodeKey, type_args: &[TypeKey]) -> Option<LocalBody>;
    pub(crate) fn record_specialization(&mut self, spec: Specialization);
    pub(crate) fn undo_specialization(&mut self, generic: &NodeKey, type_args: &[TypeKey]);
    // removes the memo row; the reserved LocalBody stays an unreferenced BodyEntry { code: None }
    // because a lowering Err stops the pipeline before snapshot, so the reservation never ships
    pub(crate) fn enter_cycle(&mut self, decl: NodeKey, owner: Spec, diag: Diag) -> TcResult<CycleGuard>;
    // on a duplicate active decl, pushes OwnedDiag { pkg: owner, diag } (the caller's ctx.diag(at,
    // "generic instantiation cycle: `{name}` instantiates itself")) before Err(())
    pub(crate) fn put_templates(&mut self, tpls: Vec<Template>);
    pub(crate) fn templates(&self) -> &[Template]; // Build owns the template table; snapshot reads it here (Template also derives Clone)
    pub(crate) fn bodies(&self) -> &[BodyEntry];
    pub(crate) fn put_body_ir(&mut self, key: BodyKey, ir: TypedIr); // last write wins: an inferred async block compiles twice under one Inst (asyncfn/block.rs:95-104, :143-158), so the end-of-drain shadow reads the final IR
    pub(crate) fn body_ir_entries(&self) -> &[(BodyKey, TypedIr)];
    pub(crate) fn konst(&mut self, key: ConstKey, value: ConstValue) -> LocalConst; // dedup by ConstKey; first-seen index
    pub(crate) fn consts(&self) -> &[PoolConst];
    pub(crate) fn body_ir(&self, key: &BodyKey) -> Option<&TypedIr>;
    // body_ir is dropped at snapshot; never in PkgCompiledData
}
pub(crate) struct CycleGuard { stack: std::rc::Rc<std::cell::RefCell<Vec<NodeKey>>>, decl: NodeKey }
impl Drop for CycleGuard { fn drop(&mut self) { /* pop self.decl from stack */ } }

// crates/rut-compiler/src/graph/inputs.rs — what the graph hands a package compile
pub(crate) struct CompileInputs<'g> {
    pub deps: Vec<BoundDep<'g>>,      // direct manifest deps only (declared(name) searches this set); the virtual prelude edge is in closure, not deps
    pub closure: Vec<BoundDep<'g>>,   // reference closure: every owner a leaf/namespace/template/key can name
    pub imports: ImportIndex,
}
pub(crate) struct BoundDep<'g> {
    pub graph_node: usize,            // graph node index — the key import leaves match
    pub pkg: Spec,                    // the exporter's package key
    pub kind: DepKind,
    pub data: &'g PkgCompiledData,
}
pub(crate) struct DeclFacts {
    pub is_async: bool, pub linkage: Linkage, pub type_params: usize,
    pub params: Vec<TypeKey>, pub ret: TypeKey, pub gated: Option<CapabilityKey>, // params/ret: the declared VALUE signature (no type-id slots; a host row's wire signature is HostRowRecord.params)
    pub marker: Option<Name>,
}
impl PkgScope<'_> {
    pub(crate) fn miss_hint(&self, in_: ModuleId, name: Name, inputs: &CompileInputs<'_>) -> Option<String>;
    pub(crate) fn unbound_hint(&self, in_: ModuleId, name: Name, inputs: &CompileInputs<'_>) -> Option<String>;
    // today's (module, Name) parameters stay; both scan deps ∪ closure compiled-data surfaces/decls
    // through CompileInputs::dep_exports_named
}
impl<'g> CompileInputs<'g> {
    // the binder's doors — reads of deps ∪ closure compiled data; the PlaceCtx read doors use them
    // for a foreign owner, and no lowering site calls them directly
    pub(crate) fn declared(&self, name: &str) -> Option<&BoundDep<'g>>;              // deps only, by manifest name
    pub(crate) fn dep_exports_named(&self, name: IdentId) -> Vec<&'g PkgCompiledData>; // deps ∪ closure surfaces/decls
    pub(crate) fn data(&self, pkg: &Spec) -> Option<&'g PkgCompiledData>;
    pub(crate) fn owner_of(&self, key: &TypeKey) -> Option<&'g PkgCompiledData>;
    pub(crate) fn iface_owner_of(&self, key: &IfaceKey) -> Option<&'g PkgCompiledData>;
    pub(crate) fn surface(&self, module: &ModuleRef) -> Option<&'g [ExportRow]>;
    pub(crate) fn resolve_export(&self, module: &ModuleRef, name: IdentId) -> Option<&'g ExportRow>;
}
// graph/imports.rs — resolved per node after its dependencies compiled
pub(crate) struct ImportIndex { /* Vec<ImportLeaf> + queries */ }
pub(crate) enum ImportTarget {
    Own { target: ModuleId, decl: Option<NodeId>, alias: IdentId },
    OwnNamespace { target: ModuleId, alias: IdentId },
    Dep { pkg: Spec, graph_node: usize, module: ModuleId, decl: Option<NodeId>, namespace: bool, alias: IdentId },
}
// Every variant carries the importing source's local `alias` (/name); a namespace leaf targets the named
// dependency's own root (pkg = that dep, graph_node = its graph node, module = its root, decl None,
// namespace=true) and binding walks that package's surfaces/follows ExportTarget rows. For a resolved
// named leaf whose surface row is ExportTarget::Decl(NodeKey), pkg/graph_node/module/decl are that
// target owner's package/node/module/decl (graph_node is ALWAYS the node of `pkg`, the package that
// owns `module` and any `decl`); namespace=false. A named leaf whose surface row is
// ExportTarget::Namespace(ModuleRef) (`import { codec } from "builtin"`) is Dep { pkg:
// target.pkg, graph_node: node_of(target.pkg), module: target.module, decl: None,
// namespace: true, alias }. Own (the base's, gaining decl/alias) and its new sibling OwnNamespace stay on the importer's own module row.

// graph/ and session — labels and diagnostics
pub(crate) struct OwnedDiag { pub pkg: Spec, pub diag: Diag } // diag.file IS the owner's module name key — stored once
// label_owned spells each key once: diag_file(labels.package_label(&d.pkg), d.diag.file)
pub(crate) struct DiagLabels { /* Spec -> package label */ }
impl DiagLabels {
    pub(crate) fn of(table: &PackageTable) -> Self;
    pub(crate) fn package_label(&self, spec: &Spec) -> &str;
}
pub(crate) fn label_owned(diags: Vec<OwnedDiag>, labels: &DiagLabels) -> Vec<Diag>;
pub(crate) fn compile_pkgs(table: &PackageTable, root: &Spec, names: &mut Interner) -> GraphOutput;
impl ProgramGraph<'_> {
    pub(crate) fn of_manifests<'a>(table: &'a PackageTable, entry_root: &Spec, roots: &[Spec])
        -> (ProgramGraph<'a>, Vec<Diag>); // C2/C3 diagnostics ride beside the graph; the one gate reports them with C1/I4/parse panels
// dev-deps are edges only for entry_root; other roots add only their manifest dependency closure
    pub(crate) fn inputs_of(&self, node: usize) -> CompileInputs<'_>;
    pub(crate) fn node_of(&self, pkg: &Spec) -> usize; // the graph node of a package — what an ImportTarget::Dep names
    pub(crate) fn store_compiled(&mut self, node: usize, data: PkgCompiledData);
    pub(crate) fn compiled(&self) -> impl Iterator<Item = (&Spec, &PkgCompiledData)>;
    pub(crate) fn resolve_imports(&mut self, node: usize, table: &PackageTable, manifest: &Manifest) -> Result<(), Vec<Diag>>;
    // per node, after its dependencies compiled and before it compiles: reads the node's own
    // loaded trees and every reached owner's PkgCompiledData from the graph node directly (the
    // node's CompileInputs does not exist yet; a re-export leaf's target may be a package the
    // importer never declared)
}

// link/mod.rs — the Linker (Phase 5)
pub(crate) struct Numbering {
    pub types: Vec<Option<TypeId>>,    // indexed by local row; open rows are None and never read (no open row is in DispatchRows); boot rows Some(Fixed)
    pub bodies: Vec<u32>,              // indexed by LocalBody
    pub ifaces: Vec<Option<u32>>,      // indexed by LocalIface
    pub slots: Vec<u32>,               // indexed by local slot OFFSET (CallI.slot / vtable-fill offsets as lowering baked them); length = the sum of non-open local ifaces' method counts
    pub consts: Vec<u32>,              // indexed by LocalConst
}
pub(crate) struct Linker<'w> {
    graph: &'w ProgramGraph<'w>, labels: &'w DiagLabels,
    /* key maps, per-package Numbering map, allocator cursors, iface_slots — private */
}
impl<'w> Linker<'w> {
    // new sizes each Numbering vector to its package's tables (types, ifaces, bodies, consts, slots =
    // the local slot count), seeds types[0..BOOT_LEN] = Some(TypeId::from_bits(i)) — the Linker's
    // numbering, not a key; optional boot rows keep their row ids and are keyed Opt(Fixed(e)) — and
    // uses one allocator cursor per id kind
    fn new(graph: &'w ProgramGraph<'w>, labels: &'w DiagLabels) -> Linker<'w>;
    pub(crate) fn link(graph: &'w ProgramGraph<'w>, root: &Spec, labels: &'w DiagLabels)
        -> Result<Program, Vec<Diag>>;
}

// crates/rut-ir — ids and op carriers
pub enum Ref<'a> { Fn(&'a mut u32), Slot(&'a mut u32), Const(&'a mut u32) }
impl Op {
    pub fn for_each_type_id(&self, f: &mut impl FnMut(TypeId));
    pub fn map_type_ids(&mut self, f: &mut dyn FnMut(TypeId) -> TypeId);
    // map_refs visits every id-bearing operand: Call.func, MakeClosure.func, MakeFuture.func,
    // HostFuture.{poll,take,cancel} (Ref::Fn); CallI.slot, MakeFutureI.slot (Ref::Slot); Const.k (Ref::Const)
    pub fn map_refs(&mut self, f: &mut dyn FnMut(Ref<'_>));
}
impl TyKind { pub fn map_ids(&mut self, ty: &dyn Fn(TypeId) -> TypeId, iface: &dyn Fn(u32) -> u32); }
impl IfaceDesc { pub fn map_type_ids(&mut self, f: &dyn Fn(TypeId) -> TypeId); }
impl Program { pub fn unsettled_ref(&self) -> Option<Unsettled>; }   // per TypeSite table (walk.rs:26): kind names the id kind, site the table, id the value
#[derive(Clone, Debug)]
pub struct Unsettled { pub kind: &'static str, pub site: String, pub id: u32 }
```

**The stage table, spelled once.** The only place the package schedule's
order lives is `pkg/pipeline.rs::run`; the walkthrough above quotes this
table, and no section restates it differently:

| stage | inputs | output | read by |
|---|---|---|---|
| `host::lay` | pkg, names, types, build | `HostRows` (bound `let mut hosts`; lent as `&mut hosts` to every later PlaceCtx stage) | `snapshot` (`host_rows`) |
| `bind::deps` | `CompileInputs` (deps ∪ closure), names, scope, types, build, `hosts` | `Bound` | `must_bind`, `snapshot` |
| `bind::must_bind` | scope, `Bound` | diagnostics | compile |
| `declare::all` | pkg, names, `inputs`, scope, types, build, `hosts` | `Vec<DeclEntry>` in `Build` (`put_decls`) and the name bindings in `PkgScope` | every later stage (`PlaceCtx::decl`'s own branch reads `Build::decl`), `snapshot` (`Build::decls`) |
| `typecheck::own` (before templates) | `PlaceCtx` | roots in `Build::body_ir` (scanned for own-reachable generic targets) | `templates::typecheck`, `bodies::run` |
| `templates::typecheck` (after `typecheck::own`, before published bodies) | `PlaceCtx` (reads `Build::body_ir_entries()`) | `Vec<Template>` (K6's four root sets and their closure) | body lowering, `snapshot` |
| `bodies::run(published)` | scope, names, inputs, types, build, `hosts`, roots::published | code/body entries (a specialization is lowered where asked) | `build_vtables`, `mint_rows` |
| `mono::build_vtables` (pass 1) | same | vtable fills for every unfilled pair in `build.dispatch().type_impls` | `mint_rows` |
| `mono::disposal_impls` | scope, types, build, `hosts` | disposal rows | `mint_rows`/snapshot |
| `build.record_offers` | build (the `offer: true` `DeclSpec::Function` rows of `Build::decls()` and their `LocalBody`s) | offers in `Build` | `snapshot` (`offers`) |
| `exports::mint_rows` | pkg, names, inputs, scope, types, build, `hosts` | `MintRows` | `snapshot` |
| `bodies::run(private)` | scope, names, inputs, types, build, `hosts`, roots::private | private code | `build_vtables` (pass 2) |
| `closed_unions` (after private bodies, before the last fill pass) | `PlaceCtx` | the enumerated instantiations, each specialized through `templates::specialize` | `build_vtables` (pass 2) |
| `mono::build_vtables` (pass 2) | same | settled vtables — fills the pairs the private band and `closed_unions` added; a pair already filled is skipped (idempotent by key); every body, the closed-union ones included, is born before it | snapshot |
| `data::snapshot` | `pkg` beside `SnapshotInputs { scope, types (rows through `rows()`/`iface_rows()`), build (decls, templates, specializations, bodies, consts, dispatch through its doors), minted, bound, hosts, inputs }` | `PkgCompiledData` | graph / Linker |

`stop_on_diags(build)` runs after each fallible stage; a diagnostic list
stops the schedule. `exports::finish` and the `exports::snapshot` that
answered `ModuleExports` are deleted with `ModuleExports`; `data::snapshot`
is the one read-half door at the end.

**Coined words, defined once:**

- **the typed IR** — `typed/`: the typecheck half's output, the lowering
  pass's input, and the form an exported generic's body crosses in. Its
  node index is `IrNode`, not the source `NodeId`.
- **lowering** — `pkg/lower/`: the pass that turns typed IR with concrete
  types into code; the only place code shape is decided (K8).
- **to place** — `Types::place`/`place_iface`: a key becomes a row or a
  descriptor of the table in hand; **to define a body** — `Build::define_body`.
- **to specialize** — `(Template, type_args) → LocalBody` by substitution,
  then one lowering.
- **generic · type template · template · specialization** — defined once, in
  §Expected behaviour "Templates": a generic is a declaration; a type
  template is `DeclSpec` field/method key expressions over `GenericParam`
  leaves; a template is the `Template` record (its `ir` is typed IR) of a
  generic body; a specialization is the `Specialization` record.
- **`CompileInputs` and `BoundDep`** — today's names, kept
  (`graph/inputs.rs`): what the graph hands a package compile. A `BoundDep`
  carries its dependency's whole `PkgCompiledData` by reference instead of
  an export view, plus `graph_node` and `pkg`; `CompileInputs` carries
  `deps`, `closure` and `imports`. This is a compile's only view of another
  package; this plan has no session-wide world type.
- **a shared body entry** — `BodyEntry { code: None }`: a body entry with a
  key and no code, a reference to a body another package compiled. The
  word *foreign* is reserved by the one-spelling law for a declaration
  another package declares; a body compiled elsewhere is *shared* (the old
  `BodyEntry::Foreign` becomes `BodyEntry { code: None }`).
- **the registration string** — `pkg::net::connect`, rendered by
  `registration` onto `FuncCode.host`; the embedder's spelling does not
  move; it is neither a key nor a lookup key.

---

## Phases — Part II (the keyed plan)

**Test rule.** Any integration test named below is a source-text gate or a public `rut-driver`/`Compiler` behaviour test; no `crates/*/tests/*.rs` asserts `pub(crate)` state, and no test-only `pub` door is added.

Each phase leaves every gate green. **The landing rule:** an item lands in
the phase that first constructs it AND first reads it — the workspace denies
every warning (`Cargo.toml`, `[workspace.lints.rust] warnings = "deny"`) and
`capsule_gate` refuses `allow(dead_code)` under `src/`, so a `pub(crate)`
item nothing reads at a phase boundary is a hard error; no phase lands
vocabulary for a later phase. "The bytes do not move" means every one of
the nine `compile_bytes.rs` digests and every existing test passes
unchanged. Phases 1–3 and 6–7 keep that judge; Phases 4–5 state their
declared deltas. Every phase's gate-list edits belong to the phase whose
tree change trips them. Tasks inside a phase own disjoint file scopes and
never consume a sibling task's output.

### Phase 0 — Re-check the base (no code moves)

**Base `04e3741d` plus Part I of the scope-chain amendment** (the three
phases A1–A3 above, landed on `main` first: the free-function inliner is
deleted, `FnScope` owns its capture law, and a field initializer is a body of
its struct). The parked-stack async law, the one-seam registry law, the
two-half user-package law `pkgs/<name>/{host,rut}`, the engine-surface home
law (`builtin` at `crates/rut-driver/builtin/`), the string-accumulation law
(`strbuild` retired) and the builtin-async law (`futures` retired; the typed
async surface in `builtin`'s `async.rut`; private launcher rows) are in the
base; `rut-std` and the old weave/engine-mint async lane are gone. Every
citation in this plan was re-read on `04e3741d`; the counts in §Ground truth
and §Measured facts are on the Part I tip. Before keyed Phase 1 starts:

1. If `main` has advanced past the Part I tip, re-cite only what the new
   commits touched under `crates/`, `pkgs/`, `docs/` or `examples/`; leave the
   rest. The files Part I moved are on the re-cite list: `body/fn_scope.rs`,
   `body/capture.rs`, `body/compile.rs`, `body/record.rs`,
   `asyncfn/block.rs`, `call/free.rs`, `call/inherent.rs`, `tyenv.rs`,
   `mod.rs`, `state/mono.rs`, `mono.rs`, and the two gates.
2. Confirm the inventory is still the 25 `ExprRef` and 11 `StmtRef` forms
   (§Measured M14); a new form joins the inventory table before Phase 1.
3. Run the contract-identifier check: every type/function named in
   §Contracts exists there or is a qualified existing type; no duplicate
   definition.

**Exit.** The tree is clean and the citations name the tree in hand.

### Phase 1 — Key algebra and the Keys memo (the bytes do not move)

**Law in this phase:** K2, K3, K14, K18's key half. Ids are still program
ids; keys are added as row metadata. No table id shape changes.

**Task — keyed/key.rs + the Keys capsule.** Scope:
`crates/rut-compiler/src/keyed/**` (new), `crates/rut-compiler/src/pkg/state/{keys.rs (new), mod.rs, types.rs, composing.rs}`,
`crates/rut-compiler/src/pkg/resolve/{inst.rs, ty.rs}`,
`crates/rut-compiler/src/pkg/declare/{collect.rs, mod.rs}`,
`crates/rut-compiler/src/pkg/bind.rs`, `crates/rut-compiler/src/graph/{inputs.rs, emit.rs}`,
`crates/rut-compiler/src/pkg/scope/{foreigns.rs, decls.rs}`,
`crates/rut-compiler/src/pkg/body/{capture.rs, fn_scope.rs, closure.rs, loop.rs, call/trait_static.rs}`,
`crates/rut-compiler/src/lib.rs` (one `mod keyed;`),
`crates/rut-compiler/tests/{keyed_keys.rs (new), stage_tree_gate.rs, public_face.rs, capsule_gate.rs}`
and the `public_face` internal-file list (no `stage_tree_gate` top-level module list exists).

1. `keyed/key.rs` per §Contracts: `NodeId`, `NodeKey`, `GenericParamKey`,
   `BindingId`, `TypeKey` (all variants including `Future`, `IfaceObj`,
   `CaptureCell`, `Derived`, `GenericParam`, `Fixed`; Phase 2 adds `Member`'s
   variant + `MemberAccess` with the recorder), `IfaceKey`, and
   `BodyKey::Node { node, type_args }` — the one `BodyKey` variant this
   phase constructs (a capture cell keys it). `NativeId`/`BodyKey::EngineNative`
   and the member/bound vocabulary are Phase 2's; `ModuleRef`, the
   `HostFamily` key and the const vocabulary are Phase 5's — each lands in
   the phase that first constructs and reads it (the landing rule). No
   canonicalizer is written
   (`TypeKey::canonical`/`IfaceKey::canonical` do not exist): the variants
   are the one spelling. All key enums derive `Clone, PartialEq, Eq, Hash,
   Debug`; `NodeId` is `{ kind: NodeKindId, idx: u32 }`.
2. `pkg/state/keys.rs`: the `Keys` capsule — its `by_id` half and
   `record` in this phase (the `by_key` half is Phase 2 Part B's) —
   boot-seeded in `Types::new()` with two shapes — `Fixed(id) <-> id` for
   every non-optional boot row and `Opt(Fixed(e)) <-> opt_row(e)` for every
   optional boot row — written at the row-creating doors of this phase,
   `intern_row`/`push_row` (`reserve_key` is Phase 5's). Through Phase 4 the
   row keeps `RutType`'s payload (`name`, `inst`, `kind`) beside its new
   `TypeKey`: `resolve/inst.rs:653-680`, `state/types.rs:147,300,346` and
   `conformance.rs:107-113` still read `inst`, and `TypeTable::intern`'s
   `(name.id, inst, kind)` scan no longer decides reuse — Phase 1's doors
   take the key, record `Keys::record(id, key)`, and reuse by KEY over
   `Keys::by_id` (a linear scan through `Keys::lookup`; its O(1) `by_key`
   half lands in Phase 2 Part B), so two rows with equal names and different
   keys never collapse and every key answers its own row. Every caller names
   its key AND passes its current render (`Name { id, text }`) — so Phases
   1–4 print the same type names (`Types::name` reads `RutType.name`; bytes
   do not move). Phase 5 rewrites the doors to `(kind, key, label)`, drops
   `inst`/`name` with their readers (K18) and passes `None` as the label,
   `Some` only on `CaptureCell`/`Derived`. Every key: fixed → `Fixed`; declared → `Decl(decl, [])` — a non-generic declaration's row AND, through Phase 4, the generic struct's template row (base `declare/collect.rs:533` interns it, `:624-648` patches its fields with `#<param>` placeholders; `resolve/inst.rs:376-380` and `exports.rs:372-409` read it): it stays laid until Phase 5, keyed `Decl(decl, [])`, and nothing asks `open` of it before then; Phase 5's `declare::all` stops laying it (the template moves to `DeclEntry::Struct.fields`; an open row like `Holder<T>` or `[T]` is laid in a template through `intern_row`/`TypeComposing` in Phase 5 Part B, and a concrete instantiation by `place`);
   instantiation → `Decl(decl, args)`; shape → children's keys; `Future<T>` →
   `Future(elem_key)` (`TypeComposing::future`, `pkg/state/composing.rs:104-106`);
   parameter → `GenericParam(owner, param)`; interface object →
   `IfaceObj(IfaceKey::Decl { decl, type_args })` (`pkg/state/composing.rs:163`'s
   `iface_id` row, its key read from a `Keys::iface` map `iface-id ->
   IfaceKey`); `respell_self` → `Derived { source, iface, concrete }`
   (`iface` = that map's key for its `iface_id`). `Keys::iface` is filled
   where an iface descriptor id is minted: an OWN interface at declare's
   descriptor push (`pkg/declare/collect.rs:773`, its `IfaceDeclInfo.node`
   giving `NodeKey { pkg: own, module: node.file, node }`); an instantiation
   at `record_iface_inst(base, args, id)` (`resolve/inst.rs:113`, `:590`,
   `resolve/ty.rs:78`: the base's key with `type_args = args.map(key_of)`);
   a FOREIGN interface at `bind_ifaces` (`pkg/bind.rs:212`), whose declaring
   `NodeKey` comes from the dep's parked `PkgScope` (`CompiledPkg.scope`)
   through a new `iface_decls: HashMap<u32, NodeKey>` on `BoundDep` built in
   `Emitter::bound_dep` (`graph/emit.rs:464-492`) from the dep's
   `IfaceDeclInfo` rows (`pkg/scope/decls.rs:455`: `id`/`node`), with
   `type_args = t.args.map(key_of)`; `ForeignIface`
   (`pkg/scope/foreigns.rs:525`) gains `key: IfaceKey`; capture cells → `CaptureCell { body, binding }`, keyed
   by the binding's `BindingId`. `mint_cell` leaves `push_row` for
   `Types::intern_row(kind, key, Some(label))` (a cell is keyed, so it is
   interned by its `CaptureCell { body, binding }` key — never by name: two
   bindings' cells share `sym::CELL`, kind and inst and differ by key, and
   the per-key reuse keeps them two rows; the amendment's row; `push_row`
   keeps one caller, `param_rows` at `pkg/state/types.rs:76`), with `body`
   read off the active `Inst` (a
   `Free`/`Method` body: the declaration's node and the substitution's
   `types.key_of` keys; a `Lambda`/`AsyncBlock` body: its source node and the
   enclosing substitution's keys). The one site that minted a cell before its
   `Local` existed — the `for..of` loop variable (`loop.rs:319-339` mints,
   the bind follows at `:404`) — binds the variable first (one `BindingId`
   from the same counter; its register is the cell's), then mints the cell
   keyed by that binding, as `promote_param` re-binds a register
   (`fn_scope.rs:255-275`); no register is allocated in a different order.
   `Local` gains `binding: BindingId`, minted
   by EVERY door that creates a `Local` — `FnScope::bind`, `bind_cell` and
   `bind_local`'s two pushes (`fn_scope.rs:153`, `:174`, `:230`, `:240`) —
   in the body's one bind order (one counter per frame; `promote_param`
   rewrites a binding's type, never its ordinal); `push_local` is never written and there is no per-body cell
   counter (`Capture` keeps today's shape here; `ancestor` joins it in Phase 2 Part A). `row_mut` patches a kind and writes no `Keys`; `Types::key_of`
   is total — a non-optional boot row answers `Fixed(id)`, an optional boot
   row answers `Opt(Fixed(e))`; `Fixed(TY_OPT_*)` is never constructed.
   `Types::new()` stays the only construction site in `graph/walk.rs` through Phase 4; it moves into `pkg/pipeline.rs` in Phase 5.
3. `TypeKey` values for bodies: Phase 2's `typed/ir.rs` records every node
   type as the row's `TypeKey` — there is no second type vocabulary; Phase 1
   keeps `FieldRow`/aliases compile-clean
   with `TypeKey`, and `pkg/state/types.rs`'s `param_rows` keys become
   `GenericParamKey`. The Phase-2 vocabulary (`BoundTarget`/`BoundRow`,
   `MemberSig`/`MemberKey` — the recorder builds a `MemberKey`, Part B's
   lowering reads it) lives in `keyed/key.rs` and lands in Phase 2, with
   `NativeId`/`BodyKey::EngineNative` and `keyed/native.rs`;
   `ConstValue`/`ConstKey`/`PoolConst` and `PlaceError` are Phase 5's, with
   their first callers.
4. Gates: add `pkg/state/keys.rs` to `STATE_FILES` and `CAPSULES`
   (`Keys`: `CAPSULES[13] -> [14]`); add `keyed/key.rs` to `public_face.rs`
   internal files; ensure `pkg/state/keys.rs` names
   `crate::keyed`, never `crate::graph` (the state-layer gate,
   `stage_tree_gate.rs:95-105`). Add `keyed_keys.rs` as a source-text gate plus public-driver behavior tests (no test-only `pub` doors): the source gate checks the two-shape boot seeding, the absence of a canonicalizer (`rg -n 'fn canonical' crates/rut-compiler/src` is empty), that `Fixed(TY_OPT_` is spelled nowhere under `crates/*/src` (the `debug_assert!` in `Keys::record` tests `OPT_ROWS` and spells no id), `Types::key_of`'s boot arm, and the binding-ordinal rule (every `Local` creation door mints); public-driver behavior tests pin the effects — `?i32` keeps its boot row `TY_OPT_I32` and its `?i32` label through `Program`/`type_name` — and all nine digests are unchanged. (`Types::place`, the label law and their gates are Phase 5's.)
5. No label door lands here: `keyed/label.rs` is Phase 5's, with
   `CompileLabels`/`GraphLabels`, its only callers (one old render site
   remains until then, and none is added).

**Judge.** Every existing test passes; all nine digests unchanged.

### Phase 2 — Record and lower: the typed IR shadows the walk, lowering is copied beside it (the bytes do not move)

**One deliverable, two ordered parts, one gate boundary.** Part A records
the typed IR; Part B copies the lowering beside the walk and reads it. The
recorder's output has no reader until Part B exists, and an unused
`pub(crate)` item is a hard error (the landing rule), so neither part is
green alone — the judge and the gates are stated after Part B. The walk
still emits the shipped code throughout; the flip is Phase 3.

**Law in this phase:** K7's shape and K8. The walk is untouched where it
emits; it gains a second output. A node's type is its row's `TypeKey` — the one type vocabulary, no `TypeExpr` mirror — and typed IR names bindings as `LocalRef`, never cells. The only substitution door is `TypedIr::substitute(params, type_args)` (`&[GenericParamKey]`, `&[TypeKey]`); it lands in Phase 5 Part B with its first caller and is not written here.

**Task — the typed IR, the Recorder and the lowering (one deliverable).** Scope:
`crates/rut-compiler/src/typed/**` (new),
`crates/rut-compiler/src/pkg/body/recorder.rs` (new),
`crates/rut-compiler/src/pkg/body/**` (the thin wrappers/`*_node` readers; `code.rs`/`compile.rs` hand the recorder's output to `Build`),
`crates/rut-compiler/src/pkg/lower/**` (new),
`crates/rut-compiler/src/keyed/native.rs` (new — the intrinsic table, re-homed from `pkg/body/intrinsic/api.rs`'s `ENTRIES`, which reads it), `crates/rut-compiler/src/keyed/key.rs` (`TypeKey::Member`'s variant + `MemberAccess`),
`crates/rut-compiler/src/pkg/{state/mod.rs, mod.rs, mono.rs, build.rs}`,
`crates/rut-compiler/src/lib.rs`,
`crates/rut-compiler/tests/{typed_vocab.rs, typed_ir.rs (both new), capsule_gate.rs, body_home_gate.rs, stage_tree_gate.rs, public_face.rs}`,
`crates/rut-driver/tests/typed_ir.rs` (new).

**Part A — Record.**

1. `typed/ir.rs` per §Contracts: `ParamBinding`/`LocalRef { up, binding }`
   (`BindingId` is Phase 1's, `keyed/key.rs`), `IrNode` (arena index, not
   the source `NodeId`), `Mark`, `TypedIr` with `params: Vec<ParamBinding>`,
   `bindings`, `ret`, `nodes`, `body`, `spans` (`pos` lands in Phase 5 Part B with
   its owner-resolved reader); `IrNodeData { kind, ty }`; `Kind`
   has exactly one variant per inventory row. `NativeId`, `BodyKey::EngineNative`
   and `keyed/native.rs` (`NativeEntry` minus `params`/`ret` — those two land
   in Phase 5 with the EngineNative body synthesis, their first reader;
   `NativeTable`, `IntrinsicClass`) land here: the recorder's `CallTarget::Intrinsic(NativeId)` and
   `MemberKey.body = Some(EngineNative(id))` are their first readers, and the
   base `ENTRIES` table moves into `keyed/native.rs` (pure data; the bytes do
   not move). `TypeKey::Member { receiver, name, access }` + `MemberAccess`
   land in `keyed/key.rs` with this part's recorder (that file joins Part A's
   scope): the recorder records an open member/field result as that
   projection key (T3). A `Call`/`Method` node also records its call-site origin
   list (`origins: Vec<TypeKey>` — the arg origins the walk's `Inst.iface_origins`
   carries today, `call/free.rs:255-301`, empty when no interface-typed argument
   has one origin; Phase 2B's lowering builds the asked `Inst`'s
   `iface_origins` from it, and Phase 4 deletes the field with
   `Inst.iface_origins`). A reference to a local is recorded as its `LocalRef`; the
   old walk still compiles a lambda through `compile_lambda_fn`, where a
   capture is the body's own trailing parameter, so for keyed Phase 2 a
   capture parameter is an ancestor binding under a local name: `Local` gains
   `ancestor: Option<LocalRef>` and `Capture` carries `ancestor: LocalRef` —
   at the creation site the looked-up `Local` answers `{ up: 1, binding:
   l.binding }` when it is the parent's own, else its own `ancestor` with
   `up + 1`; the lambda's Recorder records a reference to capture parameter
   `i` as `caps[i].ancestor`, and the `Lambda`/`AsyncBlock` node records
   `captures: Vec<LocalRef>` (the walk's order, over-captures included) and
   its child's `Inst` (both creation sites: `closure.rs:121-126`,
   `asyncfn/block.rs:85-90`) — the value the walk queued and drained it by,
   under which
   the child's own recorder files its IR, and `Build::fid_of(&inst)`
   (`pkg/build.rs:249`) answers its `FuncCode` (NOT `Build::body_of`: the
   body index holds only `inst_decl()`-Some keys, `pkg/mono.rs:50`, and
   `FnKey::Lambda`/`AsyncBlock`/`HostThunk` — and Part I's `FieldInit` —
   answer `None`, `pkg/state/mono.rs:75-82`). Both `ancestor` fields, the
   node's recorded list and its child's `Inst` die at the flip. `Kind` has
   exactly one variant per inventory row
   (including `Assert`, whose lowering emits the nil-checking read, and
   `Self` lowers to the receiver binding; `Error` is the only never-lowered form). The `*_node` readers build the `MemberKey` of a resolved method call here (`MemberSig`/`BoundRow`, Phase-2 vocabulary). `Kind::Call`/`Method` carries a `CallTarget` (`Free { decl, type_args: Vec<TypeKey> }`, `Method(MemberKey)`, `FnValue { callee, fn_ty: TypeKey }`, `Builtin(BuiltinOp)`, `Interface { iface: IfaceKey, method, method_name }`, `Intrinsic(NativeId)`, `Host { decl, type_args: Vec<TypeKey>, is_async }`, `Open { bound, method, receiver: TypeKey, method_type_args: Vec<TypeKey> }`) and the static target facts; an `Open` node records what typecheck resolved and what depends on the parameter.
2. `pkg/body/recorder.rs`: the `Recorder` capsule; add
   `("pkg/body/recorder.rs", "Recorder")` to `CAPSULES`, append `recorder`
   to `FnCompiler` (`FN_COMPILER_FIELDS` 9 → exact 10: the 9 current fields
   `fn_scope`, `pkg_scope`, `types`, `build`, `names`, `emit`, `code`,
   `env`, `flow` plus `recorder`), `INVENTORY` gains the
   file. The wrapping recipe: each `compile_*` that owns an inventory row
   becomes a thin wrapper; its old body is renamed `*_inner` and **not
   edited**, so emission cannot move:
   ```text
   // pseudo-code (not a contract snippet): the wrapper's shape with the real signature
   fn compile_binary(&mut self, node: ExprRef, op: BinOp, lhs: ExprRef, rhs: ExprRef,
                     expected: Option<TypeId>, sp: ModuleFileSpan) -> TcResult<TypeId> {
       let m = self.recorder.mark();
       let ty = self.compile_binary_inner(node, op, lhs, rhs, expected, sp)?;
       let (kind, key) = self.binary_node(node, op, lhs, rhs, ty, sp); // the *node recipe reads walk state
       let _ir = self.recorder.node(kind, key, m, sp);              // key = types.key_of(ty)
       Ok(ty)
   }
   ```
   `*_node` reads only what the walk computed: operand/result types (as
   `types.key_of(ty)`), resolved targets, and local references as
   `LocalRef`s (the walk's own capture list until the flip, reshaped; the
   IR's ancestor references after it). The recorder's output — each body's
   finished `TypedIr`, a nested body's included — is put up in `Build` under
   the body's `Inst` (the one key every body has, lambdas and blocks
   included): §Contracts' `Build` body-IR doors (`put_body_ir`/`body_ir`),
   keyed by `Inst` in Phase 2, by `BodyKey` from Phase 5 on when `Inst`
   dies.
3. **The openness rule.** A node is recorded where the walk knows its type,
   and it is **open** — its dispatch or field index left unset — exactly
   when the decision it defers is parameter-dependent: a bare `T`, or an interface object whose concrete
   type is `T`
   (`types.mentions_placeholder`, `pkg/state/types.rs:335`, applied to the
   decision's operand, not to every type that mentions a parameter). An
   `Index` or a `ForOf` whose receiver IS that bare type parameter has no
   type to record — a bare `T` has no element type — so the walk refuses it
   (`` `{name}` has a bare type parameter for its element type — a template
   cannot index or iterate it ``; the Diagnostics table, Unchanged). A
   receiver whose kind is already known (`[T]`, `Map<K, V>`, `Future<T>`) is
   decided and recorded; `[T].len()` is a `Builtin` op, not open. A target that is
   known statically (free key, member key, host async, intrinsic) is
   recorded — a host-backed free intrinsic declaration (`reflect_*`) is a
   `CallTarget::Free { decl, type_args: [] }` to its `Node` host thunk;
   every `InlineLowered` free row — launcher or codec/panic — records
   `CallTarget::Intrinsic(NativeId)` (launcher lowers to `Op::CallNat`,
   codec/panic expands inline);
   a `StackTrace`/`Weak` member call is `CallTarget::Method(MemberKey)` whose
   `MemberKey.body` is `Some(EngineNative(id))`; an open bound carries its
   `IfaceKey` and method.
4. Apply the recipe to the 11 statement arms (`pkg/body/stmt.rs`), the 25
   expression forms (`pkg/body/expr.rs:18`, `:79`), and the sub-compilers
   that own a kind: `ops.rs`, `assign.rs`, `lit.rs`, `record.rs`, `slice.rs`,
   `fstr.rs`, `closure.rs`, `loop.rs`, `when.rs`, `block.rs`, `fn_scope.rs`,
   `call/*.rs`, `intrinsic.rs`, `intrinsic/api.rs`, `asyncfn/*.rs`.
   Include `Assert` (`pkg/body/expr.rs:171-182`) explicitly.
5. `typed_vocab.rs` is a source-text gate: (1) `typed/` names no `Op`,
   `Reg`, `Label`, `Doc` or `Ast`; (2) the inventory is the AST's — read the
   `ExprRef`/`StmtRef` declarations as text
   (`crates/rut-ast/src/ast/expr/mod.rs`, `ast/stmt/mod.rs`) and assert every
   variant has a row; (3) the `Assert` row is present. `crates/rut-compiler/tests/typed_ir.rs`
   is a source gate over the recorder's `Kind` rows; `crates/rut-driver/tests/typed_ir.rs`
   pins the eight fixtures (binary, method call, a lambda whose references
   to its capture parameters are recorded as ancestor `LocalRef`s, for-of,
   when, f-string, generic body with open dispatch, and `postfix e!`/Assert) as
   public-driver behavior tests (compile + run each fixture); no test reads
   internal typed IR, whose first reader is Part B's lowering in this same
   phase and which never reaches a `Program`.
6. Gates: `body_home_gate` adds the `recorder.rs` inventory; `public_face`
   adds `typed/**` to its internal-file list; `capsule_gate` adds the
   Recorder row (`CAPSULES[14] -> [15]`, after Phase 1's `Keys`) and the
   FnCompiler field. `stage_tree_gate` gains no top-level module list (it
   has none; `public_face` owns internal-file membership).

#### Phase 2 Part B — Lower: copied beside the walk, proven equal (same deliverable and gate boundary as Part A; the bytes do not move)

**Law in this part:** K8. The lowering pass is built beside the walk; the
walk still emits the shipped code. This part **copies** the lowering logic
into `pkg/lower/`; the old `compile_*_inner` bodies are not edited.

**Part B's scope** is the task's: `crates/rut-compiler/src/pkg/lower/**` (new),
`crates/rut-compiler/src/pkg/{state/mod.rs, state/keys.rs, mod.rs, mono.rs, build.rs, sink.rs}` (`ProgramBuild::shadow_copy` lives in `pkg/sink.rs`; `Keys` gains its `by_key` half in `pkg/state/keys.rs` and `Types::lookup_key` in `pkg/state/mod.rs` — the shadow lowering turns a recorded key into the table's row),
`crates/rut-compiler/src/pkg/body/compile.rs`, `crates/rut-compiler/src/pkg/body/asyncfn/**`
(the shadow call and async call/block/host bodies),
`crates/rut-compiler/tests/{capsule_gate,stage_tree_gate,body_home_gate,public_face,word_gate}.rs`.

1. The tree, one file one concern:
   ```text
   pkg/lower/
   ├── mod.rs        the Lowerer capsule and `body` — the per-body driver
   ├── frame.rs      a binding -> a register or a cell (D13): BindingPlace/Frames (Part B); CellLaw/law/captures (Phase 3)
   ├── expr.rs       literals, paths, operators, casts, index, field, tuple, record, arrays, maps, f-strings
   ├── stmt.rs       let, assign, if, when, loops, return
   ├── call/         free · method (the ladder, D9/D10) · intrinsic (D5) · host · iface · fn_value
   ├── place.rs      PlaceCtx and the place_* helpers — the crossing context (Phase 5)
   ├── lambda.rs     closures and the capture cells (D13)
   ├── async/        await · block · host (D18) — copied from pkg/body/asyncfn/ (no weave; parked-stack law)
   └── opt/          (Phase 3, with `Code`) it runs inside Code::finish — pkg/body/code.rs:298,304; Part B's shadow runs the walk's own Code::finish over pkg/body/opt, so nothing is copied here
   ```
2. **The copy, not a move.** For each row of M1's table: copy the code the
   row cites from `compile_*_inner` into the `lower_*` that owns the node.
   Inputs change in two ways: an AST node becomes a typed-IR node, and a
   fact the walk resolved on the fly is read off that node. The old walk
   stays byte-for-byte the producer of shipped code. This is a deliberate
   temporary duplicate source code for one phase only; Phase 3 deletes the
   old emission body. No plan text may say "move, not a copy" in this phase.
3. **The order of work** (each step is exercised by the shadow judge):
   driver/frame/literals/paths/locals/return (D1, D6, D7); operators/casts/
   field/index/assignment (D2–D5, D11); free/inherent/host/fn-value calls
   (D8); method ladder/bound/union/devirtualization (D9, D10) and the
   member door; intrinsic expansions (D5); blocks/if-values/when
   (D12, D14); loops (D15), lambdas/promotion (D13); async
   function/method/host/block/await (D18), `Assert` (nil check), and D20's
   type-dependent verdicts. `Lowerer` holds `scope` and (for this part) the
   current `deps` slice; Phase 5 replaces the slice with `&CompileInputs`.
   A member question in the shadow answers from `scope`'s member doors
   (`find_inherent_member`, `builtin_impl`, `pkg/resolve/bounds.rs:41`,
   `pkg/scope/foreigns.rs:244`) — the own-type half of `PlaceCtx::member`,
   which Phase 5 completes with the placed-type arm and makes the one door.
4. **Capsules stay on `FnCompiler` in this part.** The shadow constructs
   its own private `Code`/`Flow` instances; it
   does not take the walk's fields.
5. **`FuncCode` equality** is the shadow judge: `FuncCode` already derives
   `PartialEq` (whole-`Program` equality is a pin today,
   `crates/rut-compiler/tests/param_trait_impls.rs:215-232`).
6. **Nested bodies and initializers in the shadow.** Until the flip the
   walk compiles a lambda or a block in a compiler of its own, queued at its
   creation site and compiled by a LATER iteration of the same `drain`
   (`pkg/body/closure.rs:115-130`, `pkg/mono.rs:113-149`); so a nested
   body's typed IR and `FuncCode` are not inside its parent's record — both
   are filed under the CHILD's `Inst` (the value the parent's
   `Lambda`/`AsyncBlock` node carries, Part A): the IR through
   `Build::body_ir`, the walk's `FuncCode` through `Build::fid_of(&inst)`
   (`pkg/build.rs:249` — not `Build::body_of`, whose index never holds a
   lambda, block, host thunk or initializer key, `pkg/mono.rs:50`,
   `pkg/state/mono.rs:75-82`). A root body's IR tree lowers as one unit: at
   a `Lambda`/`AsyncBlock` node the lowerer takes the child's IR by its
   `Inst` and the node's capture list (the recorded one until the flip,
   `frame::captures(&child.ir)` after it), reserves the child's capture
   parameters, pushes a child frame and lowers the child there; the child's
   `FuncCode` is compared at that point. An initializer body
   (`FnKey::FieldInit` since Part I) lowers like any root: its own frame, a
   call at the literal.
   **What the shadow takes from the walk until the flip.** Part B lands
   `BindingPlace`, `FrameMark`, `Frames` (`places`, `captures`, the
   `bind`/`place` doors). It takes exactly two verdicts from the walk, and
   both exist before any shadow runs:
   - **a binding's cell verdict** is the WALK's keyed row: binding `b` of
     body `B` is cell-backed iff `Types::lookup_key(&TypeKey::CaptureCell {
     body: B, binding: b })` answers a row — the row `mint_cell` keyed in
     Phase 1, read through Part B's `by_key` half of `Keys` (the same door
     that turns a recorded key into the table's row). The copy's lowering
     allocates the register (`new_reg`, in the walk's order — the copy's
     sequence IS the walk's; the equality proves it) and hands
     `Frames::bind(binding, place)` the place: `Cell { reg, cell: that row,
     ty }` (the copy emits the walk's `MakeRecord`) or `Reg { reg, ty }`. No `FnScope` outlives
     `FnCompiler::finish` (`finish(self)` consumes the compiler,
     `pkg/body/code.rs:296`) and no place or capture list is recorded,
     handed, or keyed by `fid`;
   - **a `Lambda`/`AsyncBlock` node's capture parameters** are its recorded
     `captures: Vec<LocalRef>` on the node (Part A), in the walk's order,
     over-captures included — so the shadow can equal the walk.
   `lower::frame::law(ir, takes_self)` (the `CellLaw` over bindings, amendment decision 7) and
   `frame::captures(ir)` (amendment decision 5 with the depth rule — a reference
   `{ up: k }` at nesting depth `d` counts iff `k > d`, as `{ up: k - d,
   binding }`) are Phase 3's, the flip, where they become the one source;
   nothing of the walk-fed reader above survives it.
   A child body reads an ancestor binding through its OWN capture parameter:
   `lower/lambda.rs` and `lower/async/block.rs` reserve one child capture
   parameter per capture entry in that order (`new_reg(cell_ty)`
   for a promoted capture, `new_reg(ty)` otherwise) before `push_child`,
   the child's `place(LocalRef { up: 1, .. })` answers that parameter, and
   the parent emits `Op::MakeClosure`'s argv entry `i` for the `i`-th capture
   `r` as the local's VALUE — a promoted (cell) capture's cell register, a
   non-promoted one's fresh read into a new register (`read_local`: `new_reg`
   + the D1 move/`GetF`; never the binding's own register — register numbering
   equals the base's) (the amendment's `Frames` contract).

**The shadow judge.** It runs in `pkg/mono.rs` at the END of `drain`
(`pkg/mono.rs:113-149`), when the queue has emptied — never inside
`FnCompiler::compile`: the walk compiles a lambda or a block in a compiler
of its own, queued at its creation site and drained later, and `finish`
consumes that compiler, so at a parent's `compile` return neither its
nested bodies' `FuncCode`s nor any frame of the walk exists. `drain`'s loop
collects the `Inst` of every body it compiles (a local of the loop) and,
when the queue empties, hands the list to the shadow: every body on it
that is a ROOT IR tree — a function's, a method's, an initializer's
(`FnKey::FieldInit`) or a specialization's; never a
`FnKey::Lambda`/`FnKey::AsyncBlock` body — runs
  `lower::body` on its recorded typed IR into a **private scratch**
  `Types` and sink (the package's table cloned through the Phase-2-only
  `Types::shadow_copy(&self) -> Types` door in `pkg/state/mod.rs`, and the
  live body/const/slot numbering cloned into a sibling `ProgramBuild`
  through the Phase-2-only `ProgramBuild::shadow_copy`, lent to
  `Build::over(pkg, &mut scratch)` — the base's `Build` borrows its sink
  (`program: &'r mut ProgramBuild`, `pkg/build.rs:51`), so the scratch is a
  cloned sink, not a copied `Build`; `Call.func`, `Const.k` and `CallI.slot`
  are sink-numbered, so an empty `ProgramBuild` cannot compare; both
  Phase-2-only doors are deleted with the shadow in Phase 3; never the live
  tables — except the body-IR table: the scratch `Build` reads the LIVE
  `Build::body_ir` entries (a Phase-2-only lend, deleted with the shadow),
  since a nested child's IR is filed there under its `Inst`), then compare,
  `emitted` being the walk's `FuncCode` at that `Inst`
  (`Build::fid_of(&inst)`, `pkg/build.rs:249`):
  ```rust
  debug_assert_eq!(lowered, emitted,
      "lowering from the typed IR differs from the walk: {fn} at pc {pc}: {op_a} vs {op_b}");
  ```
  A nested body is compared inside its root's shadow (item 6) and is never
  a shadow root. The shadow records no diagnostics and must leave the live
  `Types`, `Build` and diagnostic list unchanged (assert table lengths
  before/after). No `lower::body` call in this phase mutates the walk's live
  table. The shadow pass guards its call with `if cfg!(debug_assertions) { .. }`
  — not `#[cfg]`, which would leave `pkg/lower/**`, `lookup_key` and the
  scratch doors unused in a release build: `lower::body` still compiles in
  every profile in Phase 2 (its `debug_assert_eq!` is the no-op), so the
  module stays referenced; Phase 3 deletes all of it.

**Placeholder bodies are typecheck-only.** From Phase 2 on,
`generic_check::check`'s placeholder instantiations never invoke `lower::body`
or the shadow judge: their typed IR mentions `GenericParam` keys, which
no Phase-2 lowering can place (Phase 5's `Types::place` rejects them with
`OpenKey`). `mono::drain` takes an explicit typecheck-only path for that
check (the walk records diagnostics and discards the IR; it places no
`FuncCode`, so the end-of-drain shadow finds nothing to compare); only real
bodies are lowered/shadow-compared.
The exported-generic checks stay green through Phases 2–4; Phase 3 retires the
check's scratch emitter and table rollback.

**Judge (Parts A and B, one gate boundary).** Every existing test passes
and is a differential: a mismatch fails the test that compiles that body and
names the site. Run `rut-driver`, `rut-compiler`, the examples' suites and
`book_blocks`; all nine digests unchanged. The phase is one deliverable; the
shadow cannot pass before the lowering exists, and the recorded IR has no
reader without it.

**Gates moved with this phase:** `stage_tree_gate` (`PKG_DIRS` gains `lower`, and its `RETIRED_SPELLINGS`/`RETIRED_PHRASES` retired-word lists are deleted here), `public_face` adds `pkg/lower/**` to its internal files, `body_home_gate`/`capsule_gate` for the new lower files (`capsule_gate` +`pkg/lower/mod.rs Lowerer` and +`pkg/lower/frame.rs Frames`: `CAPSULES[15] -> [17]`; `CaptureLaw` is a plain record, not a capsule). `word_gate.rs` is DELETED here: its only test is the `CLOSURE_HOMES`/closure restriction and the retired lists (deleted words are deleted outright, never added to a retired list). No later phase re-deletes these lists; later phases keep the gates' active invariants only.

### Phase 3 — Flip: the walk stops emitting (the bytes do not move)

**Scope:** `pkg/body/**`, `pkg/lower/**`, `pkg/mod.rs`, `pkg/pipeline.rs`, `pkg/mono.rs`, `pkg/build.rs`, `pkg/sink.rs`, `pkg/generic_check.rs`, `pkg/state/{mod.rs, types.rs}`, `graph/**`, `keyed/**` type gates, tests/gates (`capsule_gate`, `body_home_gate`, `stage_tree_gate`, `public_face`, `pkg_pipeline_gate`), `AGENTS.md` (its stage-capsule sentence: `Code` is the `Lowerer`'s capsule, not the body compiler's).

**Law in this phase:** K7, K8. One path: typecheck → typed IR → lowering.

1. For each `compile_*_inner`: delete every `Op::` construction and every
   `emit(`; the function returns what it resolved — the node's value and
   type (an `IrNode`/`TypeKey`) — instead of a register. `FnCompiler`
   loses `code`; `Code` moves to `Lowerer` (the capsule row moves with it)
   with `opt/` — `pkg/body/opt/**` becomes `pkg/lower/opt/**` unchanged, its
   only callers being `Code::finish` (`pkg/body/code.rs:298,304`);
   `Captures` and `Splice` are already gone (Part I, Phases A1–A2). The
   pre-pass sets ride `FnScope` and the `Lambda` node's recorded
   `LocalRef`s until this phase; here `capture.rs` dies and with it
   `FnScope`'s name-set `CaptureLaw` — `lower::frame::law(ir, takes_self) -> CellLaw`
   over bindings replaces it, `frame::captures(ir)` replaces the recorded
   lists and Part B's walk-fed frame reader — the shadow's `CaptureCell`-row
   lookup in `Frames::bind` — is deleted — and cell
   allocation moves to `lower/lambda.rs`; `Flow`'s
   loop-label stack and definite-return flag move, its module and span stay.
   This is the only move of the capsules.
2. `drain`: typecheck (records typed IR) → `lower::body` → the existing
   `Build::place(fid, code)` sink via `Code::finish`, with the old `Inst`
   keys still in place (the `BodyKey`/`BodyEntry`/`Build::define_body` sink
   flip belongs to Phase 5). `generic_check::check` becomes typecheck-only: it
   drains the exported generic bodies through the typecheck half against
   their `GenericParam` placeholder rows, records diagnostics into the live
   `Build`, and never calls `lower::body` or emits; its private program/scratch
   `Build` (`scratch_program`, `Build::scratch`, `copy_host_sigs_from`) and
   `Types::rollback` (plus the check's mark/rollback use) die with their last
   callers here, and placeholder rows stay in `Types`. `Types::mark`/`TypesMark`
   stay for the shared-table per-package `type_impls` delta (`pipeline.rs:67,113`,
   `mono::build_vtables:187`, `graph/emit.rs:104,290`) until Phase 5 Part B
   deletes `graph/emit.rs` and replaces the delta. The shadow assertion and its
   private scratch table are deleted with the first half; lowering now uses the
   live table.
3. Async (the parked-stack law): async functions/methods/blocks typecheck to
   ordinary body typed IR and lower through the ordinary `lower::body`;
   `await` lowers to `Op::Await`, an async call to `Op::MakeFuture`/
   `MakeFutureI`, and a host async call to `Op::Call` on the `__start` host
   row plus `Op::HostFuture { cell, poll: __yield, take: __take, cancel:
   __cancel }`; there is no weave/start wrapper/frame mint. Phase 3 keeps old
   `Inst`/`FnKey` keys throughout; the `BodyKey`/`HostFamily`/`EngineNative`
   flip belongs to Phase 5 with `Build::define_body`.
4. **A child body is typed and lowered when its parent reaches it.** The walk
   types a `Lambda`/`AsyncBlock` node by pushing a child frame on the same
   compiler and recording its IR there; the list on the node is now derived
   (`frame::captures`), so E7's lambda loses its hidden parameter here.
   Until Phase 5 the sink stays `Inst`-keyed (`Build::place(fid, code)`):
   at a `Lambda`/`AsyncBlock` node the lowering asks the child's `Inst`
   (`FnKey::Lambda`/`AsyncBlock` with the creation site's substitution,
   `iface_origins: []`) through `ensure_inst` — at the same point in walk
   order the base reserved it at the creation site, so fid numbering does not
   move — lowers the child and places its `FuncCode` through
   `Build::place(fid, code)`.
   `FnScope` becomes amendment decision 4's frame chain: a push/pop pair over a parent
   link; `lookup(&self, name: IdentId) -> Option<(LocalRef, &Local)>` walks frame, parent, … and answers
   `LocalRef { up: d, binding }` (`d` frames above the body in hand) beside
   the found frame's `Local`; a miss at the root is the CALLER's fallthrough
   to `PkgScope::lookup(module, name)`; the IR records the ancestor reference
   directly, and the seven local-only questions still ask the frame in hand
   only.
   `Local.ancestor`, the node's recorded list and its child's `Inst`, the creation-site scan's
   capture use, `Capture`, `record_lambda`/`lambda_captures`/
   `record_lambda_sig`/`lambda_sig` (`pkg/sink.rs:249-268`,
   `pkg/build.rs:312-333`), `compile_lambda_fn`, `compile_async_block_fn`,
   the `FnKey::Lambda`/`FnKey::AsyncBlock` arms of `compile`
   (`body/compile.rs:41-63`) and the pre-pass walk family
   (`capture.rs:160-635`) are deleted with their last callers. The `async { }`
   block's two-pass answer inference stays a typecheck concern and runs under
   the child frame. `referenced_names`' one surviving caller, `fstr.rs:102`
   (its other two, `closure.rs:50` and `asyncfn/block.rs:35`, die with the
   creation-site scan), asks
   whether an UNCOMPILED f-string hole (`ExprRef`, `try_accumulate_fstr`)
   mentions a name — no recorded IR holds that hole — so it becomes a
   syntactic AST name scan local to `fstr.rs` (a walk over that `ExprRef`
   collecting the `IdentId`s it mentions; no capture law, no IR), and
   `capture.rs` is deleted with it — nothing of it survives the phase.
5. Gates: `body_home_gate`
   `INVENTORY` re-pinned to the new tree; `capsule_gate` `FN_COMPILER_FIELDS`
   drops `code` (10 → exact 9: `fn_scope`, `pkg_scope`, `types`, `build`,
   `names`, `emit`, `env`, `flow`, `recorder`) and `CAPSULES` moved;
   `stage_tree_gate` moves/removes old body files only where
   files are actually deleted; `public_face` and
   `pkg_pipeline_gate` re-read. The old `pkg/body/asyncfn` and
   `pkg/body/closure` files shrink to their typecheck remainders (or
   are removed with their gate rows); `pkg/body/opt` has moved whole —
   the gate diffs belong to this phase.

**Judge.** Every existing test passes; all nine digests unchanged (Phase
2's shadow established it on the same corpus). `rut-lsp` and `book_blocks`
remain green.

### Phase 4 — Origins die (the results do not move)

**Law in this phase:** the origin half of K16. Origin minting dies; there
is no inliner. Body keying stays as today (`FnKey`/`Inst`), and the
`BodyKey`/`one_body` flip with K16 lands in Phase 5 once the compiled data
exists.

**Task — origins die; every root still runs as today.**
Scope: `pkg/roots.rs`, `pkg/body/**` (all `Inst` construction users:
`call/{free,inherent,path}.rs`, `asyncfn/{await,block,call,host}.rs`,
`member.rs`, `fn_value.rs`, `closure.rs`, `intrinsic/api.rs`,
`call/trait_static.rs`, `compile.rs`), `pkg/declare/**` (`members.rs`),
`pkg/generic_check.rs`, `pkg/state/mono.rs`, `pkg/resolve/**`, `pkg/scope/**`,
`pkg/bodies.rs`, `pkg/mono.rs`, `pkg/lower/**`, `graph/**` (`emit.rs`'s builders),
`crates/rut-driver/tests/compile_bytes.rs`, `crates/rut-driver/tests/dead_code_checked.rs`.

1. `roots::private` loses its exception: the `boxed` test and its
   `continue` (`pkg/roots.rs:173-186`) are deleted, so a private function
   with an interface-typed parameter is compiled like an exported one —
   once, as a plain root. Every private non-generic body is checked, called
   or not. `pkg/bodies.rs::run` compiles each root in order with a
   continue-on-failure loop (a `failed` flag like `mono::drain`: drain that
   root's queue to its own completion, keep its diagnostics, then move to the
   next root), preserving the reservation order `root1, root1-callees,
   root2, ...` and surfacing every root's diagnostics in one compile; no
   batch-reserve-all schedule. `crates/rut-driver/tests/dead_code_checked.rs:89-95`
   is re-pinned to the two expected diagnostics (the async and boxed cases;
   `dead_gen<T>` stays silent) and its comment updated.
2. A call site no longer mints an origin list. The `iface_origins` loop at
   `pkg/body/call/free.rs:260-281` and its twins (`call/inherent.rs:293-301`,
   `call/free.rs:405-429`) are deleted; every
   non-generic callee is asked by
   its old `FnKey`/`Inst` key with no origin list. `Inst.iface_origins` dies —
   with the IR's recorded `origins` field on `Call`/`Method` nodes (the
   recorder stops recording it, the lowering stops building `iface_origins`);
   the `BodyKey::Node` ask model and `BodyKey` sink flip land in Phase 5
   (Phase 4 keeps old `FnKey`/`Inst` keys throughout).
3. A body's parameters bind untracked: the `param_origins` drain at
   `pkg/body/compile.rs:338-341` is deleted. Inside the one body, a call
   through an interface-typed parameter is `CallI`. Origin counting on
   local bindings stays (`pkg/body/fn_scope.rs:29-34`).
4. **No body is spliced into another.** There is no inliner: a callee with
   an interface-typed parameter is one body called with `Op::Call`, and its
   interface-typed calls are `CallI`, whatever its size. The call site asks
   and nothing is spliced; per-call-site cloning is a later optimization,
   not this plan's.
5. **Async bodies:** under the old keys, an exported async function still
   has its one ordinary body (Phase 5's key model names it `Node`; there is
   no start wrapper under the parked-stack law); an ordinary non-generic
   function still has one body. A generic has one body per substitution; a method's
   arguments are struct args ++ method args. Phase 4 keeps `FnKey`/`Inst`
   keys and the old `Build::place(fid, code)` sink; Phase 5 flips `Build` to
   `BodyKey`/`define_body`/`BodyEntry` and the `BodyKey::Node` asks.
**Judge.** The results do not move: `rut-driver`'s suites, the examples'
suites and `rut-vm`'s suites pass with the same output (add these to
§Gates for this phase). Code-shape pins flip with declared deltas:
`compile_bytes.rs` for fixtures with such functions (fewer bodies) and any
pin asserting a per-call-site variant. One tightening is declared: a
private function that widens an interface-typed parameter into another
interface now refuses, as an exported one already does (`pkg/body/widen.rs:196`, the `origin is untracked` refusal inside `widen_boxed`).

### Phase 5 — Local tables, the compiled data, crossing, the Linker, graph inputs and labels

**Law in this phase:** K1–K5, K9, K10, K12–K16, K18 (except the template
closure, which Phase 5 Part B adds). Ids become local; the compiled data is complete; the
Linker mints. This is one coherent deliverable; it cannot be split across
dependent tasks.

**Scope:** `crates/rut-driver/src/run/mod.rs`, `crates/rut-compiler/src/host.rs`, `crates/rut-compiler/src/pkg/body/asyncfn/**` (parked-stack host-thunk lowering), `crates/rut-vm/tests/future/**`, `crates/rut-compiler/src/filed.rs` (`InPkg<T>` dies), `crates/rut-compiler/src/keyed/**` (data.rs and label.rs are new here —
`LabelNames` + `label` land with `CompileLabels` in `pkg/label.rs` and
`GraphLabels` in `link/label.rs`, their only callers; so do `ModuleRef`, the
`HostFamily` key, the const vocabulary and `PlaceError`, with their first
callers — the landing rule; `native.rs` landed in Phase 2), `pkg/data.rs` (new, replaces `pkg/exports.rs`'s read half), `pkg/label.rs` (new), `pkg/typecheck.rs` (new, `typecheck::own`), `pkg/mod.rs`, `crates/rut-compiler/src/lib.rs`, `pkg/exports.rs` (its read half dies here; `mint_rows`/`MintRows`
survive — only `generic_check.rs` dies in Phase 5 Part B), `pkg/pipeline.rs`, `pkg/build.rs`,
`pkg/bind.rs`, `pkg/state/{mod.rs, keys.rs, types.rs, composing.rs, mono.rs, conformance.rs}`,
`pkg/resolve/{inst.rs, ty.rs, bounds.rs}`, `pkg/declare/**`, `pkg/roots.rs`, `pkg/bodies.rs`, `graph/imports.rs`,
`pkg/mono.rs`, `pkg/sink.rs`, `pkg/scope.rs`, `pkg/scope/**`, `pkg/lower/**`, `pkg/body/**` (call facts/typed IR
adjustments), `graph/{inputs.rs, walk.rs, program.rs}`,
`link/**` (new), `crates/rut-ir/src/{program/{walk,finish,mod,exports}.rs, types/{kind,table,mod}.rs}`,
`crates/rut-ir/src/program/code.rs` (a helper if the Linker needs one to map every key in `IfaceDescKeys` through its key→program-type map),
`crates/rut-compiler/src/graph/mod.rs` (`compile_pkgs`'s body and `mod emit`), tests:
`crates/rut-driver/tests/keyed_link.rs` (new), `crates/rut-compiler/tests/keyed_law.rs` (new),
`crates/rut-driver/tests/{compile_bytes.rs, record_literals.rs, field_laws.rs, dead_code_checked.rs, one_body.rs, async_basics.rs, async_host_fns.rs}`,
`crates/rut-ir/tests/{type_sites, surface_audit, types, id, eq}.rs`, `crates/rut-ir/src/types/boot.rs`, `crates/rut-vm/tests/{return_lane,builtin,one_engine}.rs` and the VM drive fixtures constructing RutType,
`crates/rut-vm/src/{interp.rs, host/boot.rs, engine/threaded/call.rs, engine/threaded/future.rs}` (comment/message wording only: `Emitter::finish` -> the Linker's `Program::finish`),
`crates/rut-lsp/src/resolve/ty_infer.rs` (its const typing follows the law; `crates/rut-lsp/tests/hover.rs:543-546` re-pins `f32` -> `f64` for `const W = 3.5;`),
`crates/rut-compiler/tests/{capsule_gate, stage_tree_gate, public_face, pkg_pipeline_gate, parsed_once, intrinsic_stub_sigs}.rs`,
and the docs listed below.

1. **`PkgCompiledData` per §Contracts**: `modules`, `surfaces` (re-export/
   namespace rows, edge `vis`, `gated`), `decls` (all `DeclSpec`s:
   `Struct` with `methods`/`linkage`/`impls`/`crossable_impls`/`requires`,
   `Enum`, `Interface`, `Method` rows with `vis`/`marker`/generics/params/
   ret/requires, `Function`, `Const { ty, value }`, `Alias`). A const has
   ONE type and value, fixed at `declare::all`: the annotation when present;
   else the initializer decides — it is `Lit(Int|Float|Str|Bool)` or
   `Unary(Neg, Lit(Float))` (exactly today's load-time shapes,
   `declare/gates.rs:155-169` and `const_lit_bits`, `host.rs:404-428`: `-inf`
   included; a negated int const is refused today and stays refused) — the type
   honors the suffix (`7u8` → u8, `1.5f32` → f32, `9i64` → i64; no suffix:
   `i32` for an int, `f64` for a float), else `bool`/`str`; the value is the
   literal's `ConstValue` (a negation flips the Float sign), fixed as the use
   will load it: an `f32`-typed const's `Float` bits are narrowed once at the
   row (`(f64::from_bits(b) as f32 as f64).to_bits()` — the base
   narrows at every use, `pkg/body/path.rs:500-508`) and an annotation that
   disagrees with the literal's kind keeps the literal's `ConstValue` as
   written. Every own and foreign use reads this one row, replacing today's two defaults (`path.rs:137-149`
   → `TY_I32` in the body, `exports.rs:885-901` → `TY_F64` on export). The
   declared behavior change: an unannotated float const is `f64` in its own
   package too (today it is `i32` at home and `f64` abroad). A const is
   crossable iff its `ty` is `f64` (plain, `f64`-suffixed, negated or
   annotated) AND its value is a `ConstValue::Float` — the base's
   `const_lit_bits` admits only a float literal or its negation
   (`host.rs:404-428`), so an annotated `export const a: f64 = 1;` keeps
   `Int` and is refused, as today; the rule `math::MIN`/`NEG_INFINITY` and
   `crates/rut-cli/tests/e2e.rs:2139-2153` already pin.
   `types` (`TypeEntry { key, kind, label }`, open rows kept — open derived by `key.mentions_generic_param()`),
   `ifaces` (`IfaceEntry { key, desc: IfaceDescKeys }`), `bodies`
   (`BodyEntry { key, code: Option<FuncCode> }`), `consts`, `offers`, `dispatch` (`DispatchRows`: `vtables`, `disposals`, `type_impls`), `host_rows` (`HostRowRecord` per declared free host/intrinsic row and per synthesized family part — a `StackTrace`/`Weak` member has none). `templates` is added by Phase 5 Part B; this phase's `snapshot`
   has the Phase-5 fields and Phase 5 Part B extends its signature. An
   initializer is a body of its struct (`BodyKey::Node { node: the
   field's declaration node, type_args: the struct's }`): a template
   `templates::typecheck` makes for every struct, lowered only by
   `templates::specialize` at a literal that omits the field. The read
   doors of §Contracts exist. `declare::all` builds the `DeclEntry` rows and
   puts them in `Build` (`put_decls`); `PkgScope` keeps only its name→`NodeKey`
   bindings (`PkgScope::lookup`) — its old declaration records (`DataDecl`,
   `EnumDecl`, `IfaceDeclInfo`, `pkg/scope/decls.rs:409,421,455`) are replaced
   by the entries read through `Build::decl`/`PlaceCtx::decl` (offers
   included: `DeclSpec::Function.offer` marks an `offer function`, and
   `roots::published` and `build.record_offers` read those entries); a
   `StackTrace`/`Weak` member's `DeclSpec::Method.native = Some(id)` is written
   there from the `NativeTable::lookup(owner, name)` hit on the declaration's
   name ids — ONLY when the owner type's declaration has `linkage ==
   Linkage::Intrinsic` (a user struct named `StackTrace`/`Weak` carries the
   same well-known name ids but not the intrinsic linkage; base gates on
   `type_is_intrinsic`, `pkg/state/types.rs:1651`).
2. **The export surface and binding.** `snapshot` lays each module's
   `surfaces` from `minted.surfaces` (own export rows) plus the export
   lane's re-export rows (`export { a } from`, never an alias — the base
   parses `as` but binds none, `graph/walk.rs:230`, `:380`; aliasing is out
   of scope), namespace rows (`export * as ns`), edge visibility
   (`export(pkg)`), `gated` capability keys, cross-package re-export
   targets as `ExportTarget::Decl(NodeKey)`/`Namespace(ModuleRef)`.
   `pkg/bind.rs` binds from the dependency's `surfaces`/`decls`/`types` by
   key and records every bound `(ModuleId, IdentId)` leaf in `Bound.sites`
   (what `must_bind` checks); `ModuleExports`, `MintedExports` (renamed
   `MintRows`) and every `Exported*` row leave `rut-ir`;
   `ns_module_path`/`module_ids`/`fn module_path`/`BoundDep.records` die
   here; `PkgScope.deps`/`set_deps` die; `PkgScope::{miss_hint, unbound_hint}`
   keep today's `(in_: ModuleId, name: Name)` and take
   `inputs: &CompileInputs<'_>` beside them, answering by scanning
   `deps ∪ closure` compiled data `surfaces`/`decls` through
   `CompileInputs::dep_exports_named(name)` (never a borrowed `BoundDep` or
   `Bound.sites`; `Bound.sites` is only the bound-leaf ledger for
   `must_bind`); `DepMod.file` is renamed `module_path` in Phase 7.
   A const's crossability is DERIVED (from the target's `DeclSpec::Const`),
   never stored, and it is READ: `resolve_imports` is its one home — it
   refuses a named import leaf or a re-export leaf whose const is not
   crossable (I2, today's module-const text), and a foreign namespace walk
   admits only `Pub` rows and a const row only when it is crossable (a
   namespace has no import leaf to refuse at, so `ns::K`'s path resolution
   is the gate). Every named or re-export leaf passes `resolve_imports`
   before any bind, so `bind::deps` carries no const arm; `resolve_imports`
   reads the graph's collected `PkgCompiledData` directly (the owner's
   `CompileInputs` does not exist yet, and a re-export leaf's target may be a
   package the importer never declared). `gated` has its one home in
   `bind::deps` from the compiled data; visibility-filtered
   `crossable_impls` is what binding extends.
3. **`pkg/lower/place.rs` is created here** — `PlaceCtx` and the
   `place_decl`/`place_shape`/`place_iface_obj` helpers (the `Lowerer` and
   `body` stay in `pkg/lower/mod.rs`; `body_home_gate` gains the row).
   **`Types::place` and `place_iface`** per §Contracts, arm-by-arm:
   `Fixed` → same id; shapes compose locally via `TypeComposing`;
   `Decl` substitutes the owner's declaration at `type_args` — the one way:
   `fields`/`impls` (owner-relative: `impls` iff the declaration's package ==
   `ctx.owner`, else `crossable_impls` — the rule §Expected behaviour
   states)/`requires`, `Linkage::Intrinsic` hidden field + intrinsic mark,
   never a row of the owner's `types` (`place_kind` does not exist);
   `place_iface` substitutes the owner's `DeclSpec::Interface` and its method
   rows the same way; `IfaceObj` lays the object row and its descriptor via
   `place_iface`; `Future(elem)` composes `TypeComposing::future(elem)` over
   its placed child (structural `TyKind::Future`, no interface descriptor);
   `CaptureCell` from the compile's table or `NotPlaced`, `Derived` by its key, `Member` through `place_member` (which asks `PlaceCtx::member_ty`: a declared member's `sig.ret`/field type, or a builtin receiver's D9 ladder result key; before the reserve: no row); a `GenericParam` key returns `Err(PlaceError::OpenKey(key))` outside substitution; memoized by
   key; own data from `PlaceCtx.scope`, foreign from `deps ∪ closure`. Delete
   the separate type-ask path (`resolve/inst.rs`'s carried placement): the
   `ask_ty`/`Emitter::instantiate` type asks move to `place` here, and the
   body-ask template path moves in Phase 5 Part B. `record_impl`'s
   placeholder-row guard (`pkg/state/mod.rs:409-416`) becomes
   sits at the recording call site: `place_decl` records `impls`/`requires`
   only for a closed row (`!key.mentions_generic_param()` — an open row
   never enters `DispatchRows`; `Build::record_impl(ty, iface)` itself
   carries no key), and a template's typecheck records none.
   `LabelNames`/`label` live in `keyed/label.rs`; `CompileLabels` in `pkg/label.rs`; `GraphLabels` in `link/label.rs`; the seven old label renders and the pushed-row
   renders call it; `TypeEntry.label` is `Some` only on `CaptureCell`/`Derived`.
   All of it lands in this phase with its callers (the landing rule).
   **The compile-side label door:** `Types::name` (`pkg/state/types.rs:28`)
   dies; its ~190 readers — the diagnostics of `pkg/body/**`,
   `pkg/resolve/**`, `pkg/declare/**` and `graph/imports.rs` — ask
   `ty_name(&self, ty: TypeId) -> Name` on `FnCompiler` and on `PlaceCtx`,
   one body over `label` (K18); `TypeComposing` renders no label.
4. **`CompileInputs`** `{ deps, closure, imports }` and `BoundDep { graph_node, pkg, kind, data }` — the base's `CompileInputs.origins` (`graph/inputs.rs:43-55`) is renamed `closure`, `BoundDep.node` → `graph_node`, `BoundDep.origin` → `pkg`: `graph/inputs.rs` builds `closure` as the least fixpoint §Expected behaviour defines — from `deps`, the node's resolved leaf targets and the prelude, adding the `pkg` of every key occurrence in each reached package's compiled data (`surfaces`, `decls`, `types`, `ifaces`, `consts`, `host_rows`, `bodies`, `specializations`, `templates` IR with its `CallTarget`s; `dispatch` and `offers` are local ids only) — and drops the direct `deps` from the list (`graph/inputs.rs:511-518`), so lookups read `deps ∪ closure` — over already-compiled data only, never the node's own placed keys (`graph/emit.rs:428-461`'s `bound_dep_origins` walk, widened to every key occurrence); the `PlaceCtx` read doors answer a foreign owner out of `deps ∪ closure`; binding reads
   the union for data but declared-name binding/capability gates read
   `deps`; `BoundDep` keeps `graph_node` and `pkg`. Because `CompiledPkg`/`ModuleExports`
   die here, `graph/walk.rs::resolve_imports`/`dep_ns_module`/`foreign_target`
   are updated in this phase to read each dependency's `PkgCompiledData.surfaces`/`decls`
   (and the owner's loaded trees) instead of `CompiledPkg.exports`; the graph shape
   and manifest stage stay unchanged until Phase 6. The `ImportIndex` leaf
   resolution and its diagnostics still move to Phase 6 with the manifest graph,
   but the index reads only the compiled-data doors from this phase onward.
5. **Lowering inputs and target facts.** `Lowerer`/`lower::body`/
   `specialize` take `inputs: &CompileInputs`, `scope: &PkgScope`; the
   `HostRows` returned by `host::lay` is bound mutably and lent as `&mut
   HostRows` (`PlaceCtx.hosts`) to every stage that constructs a `PlaceCtx`,
   so `PlaceCtx::registration` and the host-call lowering see the declared
   free rows' records (`entries`) and the family records a lowering pushes; `PlaceCtx::member`
   (the one door) answers own and placed types with `MemberKey { owner, member, receiver,
   type_args, sig, body }` (method `type_args` = struct args ++ method args);
   `PlaceCtx::decl_facts`/`registration` feed lowered call targets: calls to functions
   (plain or async) target `BodyKey::Node { node, type_args }` and emit `Call`
   or `MakeFuture`/`MakeFutureI`; a `host async function` call synthesizes
   its four `HostFamily { of, family: HostAsyncPart::Start | .. }` thunks and emits
   `Call` (`__start`) + `HostFuture { dst, cell, poll, take, cancel }` (its
   type arguments are ignored — `call/foreign.rs:41-46`; the four family
   thunks take the value signature); a plain host row reads
   `DeclFacts::linkage` and renders its registration onto both
   `FuncCode.name` and `FuncCode.host`; a generic PLAIN host row is legal, as
   in the base (the host-row type-param law, `call/foreign.rs:78-129`): the
   call checks its type arguments against `type_params` and emits one
   `Op::Const { TypeId }` per parameter ahead of the value arguments — only a
   `T` spelled in the value signature refuses (`host.rs:143-149`), and a
   generic host row used as a value refuses "is generic"
   (`host_rows.rs:199-224`); intrinsic
   targets lower through the table (`StackTrace`/`Weak` members → `EngineNative`;
   `reflect_*` → `CallTarget::Free` Node host thunk; launcher rows →
   `Op::CallNat`; codec/panic → inline); an open target resolves after
   substitution. A literal's omitted field with an initializer is a call to
   the initializer body (`Node { node: the field's declaration, .. }`),
   specialized at the site with the struct's substituted `type_args`; a lambda
   or async block inside it keys its OWN node with the same `type_args`;
   `BodyEntry` carries
   its key; `pkg/bodies.rs::run` is rewritten off `Inst`/`FnKey` to `BodyKey`
   roots and the `(scope, names, inputs, types, build, hosts, roots)`
   signature; `pkg/resolve/bounds.rs` is rewritten off `TyEmitter` in Part B.
   `roots::published`/`roots::private` exclude `Linkage::Intrinsic` free
   declarations (reflect_*/launcher/codec rows are bodyless intrinsic
   declarations); `typecheck::own` and `bodies::run` skip bodiless
   declarations, so no declaration-stub/`fill_stub` path or L1 fires for them
   (a declared code-shape delta: those stubs leave `ir_dump`, and the
   `reflect_*` host thunks are reserved before bodies — all nine
   `compile_bytes` digests re-pin in this phase; see the Judge).
   `host::lay` returns declared `HostRowEntry` rows only (one per declared
   free host/`reflect_*` row, a generic host row included) with
   `HostRowRecord`s (key, decl, params/ret, type_params — a generic row's
   count, `host.rs:234-250`; `is_async` is not stored on the record) behind
   `records`/`entries` (a plain host call targets its thunk by `body_slot` —
   see below). A `StackTrace`/`Weak` member is no
   entry and no record (no `HostRow` can be built for it — `row_of` takes a
   `Linkage::Host` free `FnNode`, `host.rs:193-283`): the first calling
   compile's lowering synthesizes the `EngineNative(id)` body at the
   reference from the member's `DeclSpec::Method.native` — `body_slot(key)`
   + `define_body(key, ..)` with
   `registration(key)` and `NativeTable::get().entry(id)`'s wire keys placed
   into the table; the Linker numbers it like any other body and lays no
   body itself). `keyed/native.rs` (landed in Phase 2) stays the one home
   of the intrinsic table, keyed by `IdentId`s (`sym::*`); a `reflect_*` row
   is no table row — it is a declared free row above. Foreign/own
   lowering of a host async call synthesizes
   the four family `HostRowRecord`s, renders registration from the key +
   owner data, defines their host-bound bodies at `body_slot(key)`, and
   pushes each record through `HostRows::push_synthesized(record)` (no
   HostRow/module/leaf metadata needed); `snapshot.host_rows` is
   `HostRows::records().cloned().collect()` over declared + synthesized records.
   The `PlaceCtx.body` field is read by `lower/lambda.rs`'s cell mint (the
   body whose binding is captured) — `lower::body(ctx, key, ..)` sets it on
   entry and restores it on exit, so a nested child's lowering sees its own
   key — and the `body_key` door by every call site's target lookup.
   `Build` absorbs `ProgramBuild` (`body_slot`, `define_body`, offers and
   diagnostics), flips the body sink from old `Inst` fids to
   `BodyKey`/`BodyEntry`/`define_body`, and `pkg/sink.rs` dies; the old
   `Build::place` is renamed `define_body`.
6. **The schedule** per default decision 4: `run` performs the stage table in
   order; `typecheck::own` walks every own root in order with
   continue-on-failure (keeps each root's diagnostics and returns `Err(())`
   only after all roots, so the two-diagnostic `dead_code_checked` pin holds); `exports::mint_rows` stays after published bodies,
   vtables, disposal and offers, before private roots, and returns
   `MintRows` (no async start wrappers exist under the parked-stack law);
   `build.record_offers` and closed-union enumeration are
   in the schedule; `data::snapshot` is the one read-half door at the end,
   taking `minted`, `bound`, `hosts` (the templates, specializations, bodies
   and consts are read from `build`'s doors — never carried twice);
   `exports::finish`/the old export snapshot die. `enumerate_closed_unions`
   reads the package's declarations/templates, not `ModuleExports`.
7. **The Linker** per §Contracts: assign type/iface/const/body ids first
   (skip `open` rows; boot `Fixed` maps to itself), lay rows and key-based
   descriptors in a second pass using both maps; `IfaceObj` uses the iface
   map; labels via `GraphLabels`; build `Numbering` once and fill its
   vectors across passes (`assign_bodies` does not overwrite); the slot
   table from final topological iface order — per-package `Numbering.slots`
   is indexed by local slot OFFSET and sized to the package's slot count
   (per interface: local start `L` -> final start `F` maps the whole range `L+k -> F+k`)
   (the sum of its non-open interfaces' method counts): enumerate the
   non-open local interfaces in local order, and each one's local start
   offset maps to its final start slot;
   renumber each kept body through in-place `map_type_ids`/`map_refs`
   (`Ref::Fn/Slot/Const(&mut u32)`); assemble `Program` with `DispatchRows`
   mapped/deduped/deterministically ordered and default `None` rows for all
   final types; `Program.name = labels.package_label(root).to_owned()`; `unsettled_ref`;
   `Program::finish` (D19). `Linker::link(graph, root, labels)`;
   L1–L4 diagnostics use `DiagLabels`. The five `Emitter::finish`
   comments/unreachable messages (`crates/rut-ir/src/program/finish.rs:15`,
   `crates/rut-vm/src/interp.rs:5`, `host/boot.rs:5,102`,
   `engine/threaded/call.rs:173,175`, `engine/threaded/future.rs:80,83`) are
   reworded to the Linker's `Program::finish`, so acceptance 1's
   deleted-identifier grep stays empty.
8. **Diagnostics and labels.** `OwnedDiag { pkg, diag }` — the `Diag` is
   born keyed by `PlaceCtx::diag`, its `file` the owner's module NAME key;
   `Build::err(pkg, diag)` takes the owner and the diag; template-lowering
   diagnostics carry the template owner's `Spec` (span owner-relative),
   rendered by `compile_pkgs` via `DiagLabels` through `diag_file(label, key)`; no
   `PkgFiles`/`PkgScope` in `link/`/`keyed/`; `LabelNames::decl_name` etc.
   read records/scopes, never source.
9. **Tests and gates.** `keyed_link.rs`: the diamond, shared body owner,
   two consumers of one host async family one four-part row, same-named
   decls keep own bodies (44), determinism, missing body L1, host row keyed
   by declaration, engine native
   (StackTrace/Weak) vs declared reflect_* host thunk vs launcher `CallNat`,
   async call over shared ordinary body, re-export origin in closure, generic in `mid`
   returning `base::Pair` places in `app`,
   `a_transitive_owner_through_a_concrete_field_is_in_the_closure` (`app`
   declares only `mid`; `mid`'s struct has a field of `base`'s `Pair`),
   `a_template_call_target_pulls_its_owner_into_the_closure` (a `tasks`
   template calls `builtin`'s `sleep`; `app` declares only `tasks`),
   two packages with different iface order keep distinct slots, and
   `a_multi_method_interface_keeps_its_slot_offsets` (interfaces of two and
   one methods, differently ordered in the two packages; `CallI` and
   `MakeFutureI` slots both),
   `a_closed_union_specialization_gets_its_vtable_fill` (today's L2 lifts),
   `a_non_crossable_const_import_is_refused` (an exported `i32` const),
   `an_unannotated_float_const_is_f64_in_its_own_package`,
   `an_unannotated_negated_float_const_is_f64_and_crosses` (`-2.5`),
   `a_suffixed_const_keeps_its_suffixed_type` (`1.5f32` is `f32`, not crossable),
   duplicate import paths share one row,
   `host_rows.rs` keeps `a_generic_host_row_used_as_a_value_refuses` and gains
   `a_generic_host_row_call_prepends_its_type_ids` (the base thunk keyed
   `Node { node, type_args: [] }` with `type_params` on its record; one
   `Op::Const { TypeId }` per parameter ahead of the value arguments),
   `one_body.rs`: `a_private_function_with_an_interface_parameter_compiles_once`,
   `a_callee_with_an_interface_parameter_keeps_its_indirect_calls`,
   `a_dead_private_function_with_an_interface_parameter_is_still_checked`;
   a cross-package generic template calls its owner's private async helper
   (`a_cross_package_generic_template_calls_a_private_async_helper`), an
   exported body awaiting a private/forward async helper compiles it once
   (`an_exported_body_awaiting_a_private_async_helper_compiles_once`), and
   self-recursive and mutually-recursive private async helpers terminate
   (`a_recursive_private_async_helper_lowers_once`,
   `a_mutually_recursive_private_async_helper_lowers_once`).
   `keyed_law.rs`: contract closure, exhaustive matches, local-id indexes,
   structural `Opt`, boot `key_of`, `TypeEntry` fields/label cases, open
   rows, source gates for `Op::`/`Doc`/`Ast`/`PkgScope` (including "no `Op::`
   under `pkg/body`", added when this file is created). `intrinsic_stub_sigs.rs`
   is re-pinned to the new intrinsic model: the old `StackTrace$capture`
   declaration-stub assertion is replaced by the EngineNative row
   `builtin::capture_stacktrace` (host `Some`, NativeEntry wire params/ret;
   the caller's D5 Mint expansion produces the declared `StackTrace` result;
   `fill_stub` and the bodiless declaration-stub pass die). Gates re-pinned:
   `stage_tree_gate` (`PKG_FILES` −`sink.rs` +`data.rs` +`label.rs` +`typecheck.rs`; `STATE_FILES` removes `mono.rs` when `FnKey`/`Inst`/`InstKey` die; `PKG_DIRS` +`lower` already landed in Phase 2; `link/` is crate-root, not in `PKG_DIRS`),
   `capsule_gate` +`link/mod.rs Linker`, −`("graph/walk.rs","GraphWalk")`, −`pkg/sink.rs ProgramBuild` (`CAPSULES[17] -> [16]`: one added, two removed; `PlaceCtx` is an open handle every stage reads through — as `FnCompiler` is — and gets no capsule row); Part B's −`graph/emit.rs Emitter` makes it `[15]`; the `generic_check.rs`/`templates.rs` gate rows move in Part B),
   `public_face` adds `link/**`, `keyed/**`, `pkg/data.rs`, `pkg/label.rs`, `pkg/typecheck.rs` (`pkg/lower/**` already landed in Phase 2); deleted identifiers are removed from
   source in this phase (no retired list, alias or re-export; the
   retired-spelling registry's lists were deleted in Phase 2);
   `pkg_pipeline_gate`'s stage exceptions, `parsed_once` and the per-package
   span tests are updated for owner-qualified template spans. Docs: `docs/src/reference/compiler.md`,
   `compilation-model.md` (stage table), `structs.md` (carried defaults),
   and AGENTS.md's type/key and stage-capsule laws are updated here; `mdbook build docs` after.
   `cargo nextest run -p rut-driver --test keyed_link`; `pkg` tests;
   existing suites' outputs unchanged except declared code-shape deltas
   (`compile_bytes` from this phase; each delta written beside it).
10. **Phase 5 has one gate boundary:** the template/Emitter deletion work
    listed as Phase 5 Part B is Part B of this same phase (no commit/gate boundary
    between them). The compiled data's `templates`/`specializations`,
    crossing, Linker and old-path deletion all land together; `Emitter`,
    `TyEmitter`, `ask_ty` and `graph/emit.rs` die in the same phase as the
    types they still import.

**Judge.** `rut-compiler`'s gates and `keyed_link`/`keyed_law` pass; the
existing tests' program output is unchanged; `compile_bytes` digests move
only where a declared delta says so — the declared code-shape deltas are
(a) a specialization's `FuncCode.name` — `<decl name><args>` (`first<i32>`)
where the base names the bare declaration (`pkg/body/compile.rs:436`),
which moves `bytes_generic_struct_with_methods` (`get`/`pair_with`),
`bytes_generic_fn_and_method_called` (`pick`/`first_arg`) and
`bytes_cross_pkg_generic_method` (`first`), each re-pinned with that delta
written beside it; (b) the unannotated float const's `f64` type at home; and
(c) every intrinsic declaration-stub body dies (`fill_stub`: the five
non-generic intrinsic free stubs — panic/encode_utf8/decode_utf8/
decode_utf8_lossy/sleep — and the six `StackTrace`/`Weak` member stubs) and
the `reflect_*` rows become empty-code host thunks `host::lay` reserves
before bodies, so every `ir_dump` function index shifts and ALL NINE
`compile_bytes` digests are re-pinned here with that delta written beside
them (a host thunk's `FuncCode.name` is already its registration string in
the base, `pkg/body/asyncfn/host.rs:34-36` — no delta there); all phases'
gates green.

#### Phase 5 Part B — Templates: the ask dies (same gate boundary; no separate phase)

**Law in this phase:** K6, K9's template half, default decisions 8 and 26. The compiled data
gains `templates`/`specializations` and the schedule its
`templates::typecheck` stage; the Emitter ask path dies.

**Scope:** `pkg/templates.rs` (new, from `pkg/generic_check.rs`),
`pkg/generic_check.rs` (delete), `pkg/roots.rs`, `pkg/mono.rs`, `pkg/bodies.rs`, `pkg/body/**` (remaining call sites),
`pkg/lower/**`, `pkg/resolve/{inst,ty,bounds}.rs`, `pkg/state/**`,
`pkg/data.rs`, `pkg/pipeline.rs`, `graph/**` (removal of graph emit's last
callers), `crates/rut-compiler/src/graph/emit.rs` (delete),
`crates/rut-compiler/tests/{capsule_gate,stage_tree_gate,public_face,body_home_gate,pkg_pipeline_gate}.rs`,
`crates/rut-driver/tests/templates.rs` (new), `crates/rut-driver/tests/{emit_instantiation.rs → specialization_order.rs, final_id_falsifiers.rs}`,
`crates/rut-ir/tests/type_sites.rs`, `AGENTS.md`, `docs/**`.

1. `templates::typecheck` replaces `generic_check::check`
   (`pkg/generic_check.rs:147-257`): for every template root — every
   exported generic function AND every public BODIED method of EVERY
   declared struct, exported or not (read from `Build::decls()` →
   `DeclSpec::Struct { methods, .. }` → `Build::decl(method_key)` →
   `DeclSpec::Method`, as base `roots::templates` iterated every struct's
   methods, `pkg/roots.rs:234-242`; `roots::templates` and `TemplateDecl`
   die here), whose owner or method is generic (a generic method of a NON-generic struct —
   `reflect::Value::of<T>` — included; a `public` method of a PRIVATE
   generic implementor too: its vtable fill is a body `build_vtables` asks
   for, and a consumer places the private `Impl<T>` an exported `make<T>`
   constructs),
   async included (a bodiless member — an
   interface method, a `Weak` intrinsic member — has no template; the root
   filter KEEPS the visibility test — `DeclSpec::Method.vis ==
   FieldVis::Pub` (base `pkg/roots.rs:237`'s `md.vis() != Some(Vis::Pub)`; a
   method without the `public` member dial — unannotated or `public(pkg)` —
   is no root, and its diagnostics stay latent until a declared fill pulls
   it in (the edge below)) — and has NO `is_async` arm: base's `||
   md.is_async()` is gone, since a generic async method is an ordinary
   template now and the Emitter ask it leaned on is deleted here), every
   struct's initializer bodies — exported or not, generic or not, each
   typechecked HERE as a template over the struct's parameters and never a
   `typecheck::own` root (nested initializer IR followed transitively) — the
   generics an own body root may specialize, scanned from
   `Build::body_ir_entries()` (recorded by `typecheck::own`: every
   `CallTarget::Free`/`Method`/`Open` whose callee is a generic declaration or a method of a generic struct (owner or method generic),
   transparently through nested `Lambda`/`AsyncBlock` IR and record/initializer
   chains) — and the transitive private-generic closure those four sets
   reach. A fifth edge closes the declared fills: for every
   `TypeKey::Decl { decl, type_args }` that any scanned IR or exported
   declaration mentions, each method of `decl` implementing a method of one of
   `decl`'s own `impls` (the owner-relative rule's list; a consumer's own
   placement reads only `crossable_impls`, whose templates the owner's scan
   ships) brings its template in when its owner or itself is generic — even a `public(pkg)` one — because a placed type
   declares a vtable fill for every such pair (`build_vtables` is a body-ask
   site), and a package-local conformance's fill must find its template. A
   non-`public` generic method whose type no scanned IR mentions stays latent.
   The walk typechecks each body with parameters bound to their `GenericParam`
   rows and records typed IR (the initializer-body scan records generic
   helpers called from initializers transitively).
   Nothing is emitted, so the remaining placeholder stubs lose their last
   callers (`reserve_scratch`, `mint_member_stub`, `defer_value`'s stub, the
   stub lanes of `call/placeholder.rs` die; `Build::scratch`, `scratch_program`,
   `copy_host_sigs_from` and `Types::rollback` already died in Phase 3 with
   the typecheck-only `generic_check::check`). `enumerate_closed_unions` moves
   from deleted `pkg/generic_check.rs` into `pkg/templates.rs` and runs at the
   separate `closed_unions` stage BEFORE the last `build_vtables` pass — it is
   the last body-producing stage, and a closed-union specialization that
   instantiates an interface implementor gets its vtable fill from that pass
   (today base refuses such a program with L2). `Template { decl:
   NodeKey, name: Name, params: Vec<GenericParamKey>, ir: TypedIr }`; `templates` is the
   closure. A field initializer's template is recognized by
   `decl.node.kind == NodeKindId::FieldDecl` (its `decl` is the field's
   declaration node, the initializer body's own node) and carries `name` =
   the synthesized `<struct>$init.<field>` (Part I's `inst_name` spelling); an open row
   (`Holder<T>`, `[T]`) is laid through `Types::intern_row`/`TypeComposing`,
   never `Types::place`; `PkgCompiledData.templates` (K6's root set and its closure)/`specializations` are added to `PkgCompiledData` and `snapshot` reads them from `Build`'s doors (signature and
   call updated together).
2. `templates::specialize` — `ir.substitute(params, type_args)` (exact
   `GenericParamKey`), `shape_of(ctx, tpl, type_args)` (a specialization is named
   `<decl name><args>` — `first<i32>`; a nested lambda or async block keeps
   today's `lambda@{idx}` / `async@{idx}` spelling — the node's index in the AST store, `pkg/mono.rs:86`), `lower::body`; returns
   `TcResult<LocalBody>`; the six body-ask sites call it:
   `call/foreign_generic.rs:205`, `call/foreign_struct.rs:373`,
   `call/trait_static.rs:452-453` and `:505`, `body/member.rs:79-82`
   (which today swallows its `Err`), `pkg/mono.rs:260`. The in-progress
   stack keyed by the active declaration's `NodeKey` catches a cycle with the existing
   diagnostic text and owner span; a same-key recursive call of a generic
   function or method returns its reserved `LocalBody` because `specialize`
   checks `find_specialization`, reserves `body_slot(key)` and records the
   `Specialization` BEFORE lowering (calling `Build::undo_specialization` on
   Err; the reserved slot stays an unreferenced `BodyEntry { code: None }`
   because the pipeline stops); `specializations` memoizes. The same-key
   return is uniform: a recursive initializer (the nested spelling, through
   another initializer, or through a function) is ordinary recursion and
   answers its reserved `LocalBody` like a recursive function.
3. A template's `spans`/`pos` are owner-resolved; `lower::body` does not
   call consumer `PkgFiles`; a specialization diagnostic is an `OwnedDiag`
   with the template owner `Spec`, its `Diag` born keyed by `PlaceCtx::diag`; `FuncCode.spans`
   on a specialized body carry the owner's module file key.
4. `Emitter::{emit, instantiate, compile_body, compile_body_inner}`,
   `TyEmitter`, `ask_ty`, `graph/emit.rs` and its `capsule_gate`/
   `public_face` entries die; `emit` leaves every stage signature (the
   list is §Current situation 2's 26 parameters, not §Ground truth 3);
   a compiled node carries its compiled data instead of a parked scope;
   `Build::lend_program` dies with its last callers (`Types::rollback` already
   died in Phase 3; `Types::mark`/`TypesMark` die here with the last
   `graph/emit.rs` users as the shared-table delta is replaced).
5. Gates move here: `stage_tree_gate` `PKG_FILES` removes `generic_check.rs`
   and adds `templates.rs` (count updated in this phase, not earlier;
   `typecheck.rs` is already in `PKG_FILES` from Phase 5);
   `capsule_gate` removes `graph/emit.rs Emitter`, changes
   `FN_COMPILER_FIELDS` from 9 to exact 10 (`fn_scope`, `pkg_scope`, `types`,
   `build`, `names`, `env`, `flow`, `recorder`, plus `inputs` and `hosts`), and
   splits its lifetime shape as `FnCompiler<'a, 'b>` with `pkg_scope: &'b
   PkgScope<'a>`, `types: &'b mut Types`, `build: &'b mut Build<'a>`, `names:
   &'b mut Interner`, `inputs: &'b CompileInputs<'a>`, `hosts: &'b mut HostRows`
   so typecheck builds a transient `PlaceCtx<'a, 'g>` for a shorter `'g` by
   reborrowing those fields for `Types::place` and the crossing read doors; it
   drops any
   template-check capsule whose file is gone; `public_face` removes `graph/emit.rs` and
   adds `pkg/templates.rs`; `Emitter`/`TyEmitter`/`ask_ty` and the placeholder
   words are deleted from source (no retired registry, no alias); `pkg_pipeline_gate` exceptions for
   `graph/emit.rs` leave; `body_home_gate` updates the template root; AGENTS.md's stub-signature
   law is rewritten: bodiless intrinsic members no longer run a declaration-stub signature pass —
   StackTrace/Weak members carry `DeclSpec::Method.native` and the first
   calling compile's lowering synthesizes the `builtin::{host}` EngineNative
   body from NativeEntry's wire signature at the reference (well-formed rows
   still record no diagnostic).
6. Tests `templates.rs`: `a_field_initializer_lambda_specializes_per_struct_args` (same and cross-package `Holder<i32>`/`Holder<str>` double instantiation); `a_field_initializer_calls_an_owner_private_generic_helper` (exported `Style` initializer calling private `helper<U>` across packages); `a_field_initializer_pulls_nested_private_struct_initializers` (nested initializer IR transitively pulls its helpers); consumer specializations compile `select2`, `select_all` and `completer` through ordinary async blocks/launcher `CallNat` (`a_consumer_specialization_compiles_select2`, `..._select_all`, `..._completer`; no engine mint/frame rows); the three `compile_bytes.rs` specialization digests keep one home there (`compile_bytes.rs:375-431` — `templates.rs` does not restate them); `a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer`;
   `a_lambda_inside_a_generic_specializes_per_enclosing_substitution`;
   `an_async_block_inside_a_generic_body_specializes_with_the_enclosing_substitution`;
   `a_private_generic_helper_is_in_the_exported_template_closure`;
   `a_shadowed_struct_and_method_generic_do_not_collapse`;
   `a_cross_package_generic_async_method_specializes` (`await h.get()` on a
   consumer's `Holder<i64>`); `a_field_initializer_body_and_its_lambda_are_two_bodies`
   (a lambda-initialized field: the literal's `Op::Call` and the lambda's
   `Op::MakeClosure` name two fids); `a_recursive_field_initializer_is_ordinary_recursion`
   (through a function and through another initializer: the program links,
   and under `--fuel` it traps `OutOfFuel` — recursion is the program's own);
   `an_instantiation_cycle_is_one_diagnostic_with_the_owner_label`;
   `a_template_diagnostic_renders_with_the_owner_label`. The existing
   `emit_instantiation.rs` order pins are re-pinned to the new Linker rules
   (no template row / row.inst) and the file is renamed
   `specialization_order.rs` — a test is not named for a retired mechanism;
   `final_id_falsifiers.rs`
   `:177` re-pinned (a template leaves nothing in the program); the
   `type_sites` `inst` row change is done with the deleted field.

**Judge.** The digests are Phase 5's — its declared deltas included;
`templates.rs` passes; no `graph/emit.rs`; all gates green (one gate
boundary with Phase 5's first part).

### Phase 6 — The ProgramGraph is the manifests' and import resolution is a stage

**Law in this phase:** K12 and the import-stage half of §Diagnostics. The
file-import-cycle law stays landed (G7).

**Scope:** `crates/rut-compiler/src/graph/{program.rs, walk.rs, imports.rs, inputs.rs, mod.rs}`,
`crates/rut-compiler/src/session/mod.rs` (multi-root `check_program`),
`crates/rut-compiler/tests/{keyed_law.rs, stage_tree_gate.rs}`,
`crates/rut-driver/tests/{keyed_link.rs, modules.rs, dep_dedup.rs, specifiers.rs}`,
`docs/src/reference/compilation-model.md`.

1. `ProgramGraph::of_manifests(table, entry_root: &Spec, roots: &[Spec]) -> (ProgramGraph, Vec<Diag>)` per §Expected
   behaviour: every `deps` row (and root `dev-deps`) is an edge; C2/C3 diagnostics
   are returned beside the graph for the one gate (no pre-gate `Err`); the
   prelude is every non-prelude node's virtual dependency (`prelude_spec !=
   spec`); a declared unimported dep is a node; C2/C3 diagnostics; the
   import-site/site-less `collect_pkg` split dies. `check_program` passes
   every loaded package's `Spec` as roots (the session's loaded set), not
   only the entry root. A declared dep's offers ship too (default decision 17):
   `Program::offer` answers the first topological match, so a dependency's
   `offer function main` can pre-empt the root's — the consequence is
   declared here, not discovered at run.
2. `resolve_imports` is an explicit per-node stage after collection and
   after a node's dependencies have compiled: build that node's
   `ImportIndex` from the node's own loaded declaration/module trees and
   its dependencies' compiled `surfaces`, resolve each leaf once to
   `ImportTarget::Own { target, decl: Option<NodeId>, alias }`,
   `OwnNamespace { target, alias }` or `Dep { pkg, graph_node, module,
   decl: Option<NodeId>, namespace, alias }` (graph_node always names the owning pkg; a
   namespace leaf targets that dep's root; a named leaf whose surface row is
   `ExportTarget::Namespace(ModuleRef)` — `import { codec } from "builtin"`,
   `import { reflect } from "builtin"` — is `Dep { pkg: target.pkg,
   graph_node: node_of(target.pkg), module: target.module, decl: None,
   namespace: true, alias }`; a named re-export leaf stores the target row's
   owner); `resolve_imports` refuses a named or re-export leaf whose const
   is not crossable with today's module-const text (I2);
   `binding_sites` matches
   `BoundDep.graph_node` and the owner module inside that dep's data, never a
   bare `ModuleId` across packages. The pre-compile gate collects every
   parse panel, unresolved manifest head (C2) and package/file cycle
   (C1/C3) (the doubled-spelling I4 gate lands in Phase 7 with the rekeyed
   tree); `resolve_imports` collects unresolved
   leaf (I1), unexported/wrong-visibility (I2), cyclic re-export (I3), and
   capability-gated refusal (I2 gated) is in `bind::deps`; `CollectedPkg`
   carries `pkg, deps, imports`; the import resolution diagnostics are in the table.
3. `keyed_link.rs` gains `a_declared_unimported_dependency_compiles` (a clean manifest-declared dep with no import edge is a node) and `a_declared_unimported_dependency_with_a_broken_file_is_a_gate_error` (a broken parse panel of any loaded node is a gate error under K12), and the re-export origin/generic-through-mid tests; tests asserting an unimported dependency's absence re-pin.
4. `compilation-model.md` reverses its import-driven paragraph; `mdbook
   build docs` and `node scripts/deploy.cjs --book --dry-run`.
5. Gate edits: any file additions/removals in `graph/` in the same phase;
   `stage_tree_gate` no change to `PKG_FILES` unless a file is added/removed.

**Judge.** `rut-driver` modules/dep_dedup/specifiers/keyed_link pass; the
nine digests unchanged; `keyed_law` contract checks pass; every gate green.

### Phase 7 — The module tree is keyed by its file (the bytes do not move)

**One task deliverable (ordered substeps 7a → 7b → 7c).** The compiler/tree/loader, editor and docs edits are one task in one gate boundary, edited in this order: 7a compiler/tree/loader, 7b editor, 7c docs/AGENTS. No parallel sibling consumes a mid-flight API; the gate is green at the end of the task.

**Law in this phase:** K11 and K15's spelling. A module is its file; the
file's path is the **module path**, the stem is a name. This phase does not
depend on Phase 5/6's dead names (`BoundDep.records`, `ns_module_path`,
`fn module_path` are already gone and are not renamed here).

**The old law / word.** `ModuleTree` keys a row by the stem and stores the
stem: `Node { key, record, reexports }` and `by_key: BTreeMap<Box<str>,
ModuleId>` (`module_tree.rs:33-42`, `:70-76`); `add_row` computes the stem
with `ModuleEdges::key_of` and lays/reuses by it (`:122-140`); every lookup
goes through the stem — `row_of_key` (`:195-197`) and the re-export walks
(`:242-263`, `:271-279`). The editor's `Stamp.record` is "the file's path
relative to its package's `src/` shell" and `Stamp.mod_path` is "the module
key" (`crates/rut-lsp/src/world/mod.rs:99-104`); `ModuleTree::record`
hands back the file (`module_tree.rs:188-192`, pinned by
`tree.record(layout) == "layout.rut"`,
`crates/rut-compiler/tests/module_tree_builder.rs:30`) while
`fn module_path(scope, m)` hands back the stem's segments
(`pkg/exports.rs:920-927`). The file becomes `module_path`; the stem is
`ModuleEdges::name_of`'s derived name.

```rust
// crates/rut-compiler/src/module_tree.rs
struct Node { module_path: Box<str>, reexports: BTreeMap<Box<str>, (Vis, ReexportTarget)> }
pub struct ModuleTree {
    nodes: Vec<Node>,
    by_module_path: BTreeMap<Box<str>, ModuleId>,   // the module path -> its row (tree lookup)
    doubled: Vec<DoubledSpelling>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoubledSpelling { pub name: Box<str>, pub first: ModuleId, pub second: ModuleId }
// crates/rut-compiler/src/lib.rs re-exports `DoubledSpelling` on the root face (public_face 33 -> 34)
impl ModuleTreeBuilder {
    /// THE row door: lay `module_path`'s row, keyed by its module path; a file already laid answers its row
    pub fn add_row(&mut self, module_path: &str) -> ModuleId;
}
impl ModuleTree {
    pub fn module_path(&self, id: ModuleId) -> &str;
    pub fn name(&self, id: ModuleId) -> String;                // ModuleEdges::name_of(module_path)
    pub fn name_segments(&self, id: ModuleId) -> Vec<String>;
    pub fn row_of_module_path(&self, module_path: &str) -> Option<ModuleId>;
    pub fn row_of_stem(&self, stem: &str) -> Option<ModuleId>; // "" returns Some(ModuleId::ROOT) before probing; non-empty calls ModuleEdges::probes
    pub fn doubled(&self) -> &[DoubledSpelling];
}
// crates/rut-compiler/src/mods/mod.rs
pub struct ModuleSource { pub text: String, pub module_path: String }
impl ModuleEdges {
    pub fn name_of(module_path: &str) -> String;   // was key_of; the same five lines
    pub fn name_segments(module_path: &str) -> Vec<&str>; // pure source-free segments of name_of(module_path); registration renderer reads this (no ModuleTree)
    pub fn probes(stem: &str) -> (String, String);               // the one probe law; row_of_stem calls it
}
```

`add_row` records the doubled spelling as it lays; the frozen tree's
`row_of_stem` is the one stem door and calls `ModuleEdges::probes` (never
re-spelling the probe order). The compiler load does not `assert!` on
`doubled()` for user input and remains infallible; the graph gate reads
`pkg.modules.doubled()` and emits the I4 diagnostic naming both module paths
(with the gate's label/span). The editor still reports `doubled()`
(completion builds the tree from the package's stamped files, not "the file
it holds"). The load sorts rows by `name_of(ModuleSource.module_path)` —
same order, so no `ModuleId` moves.

| caller | today | from this phase |
|---|---|---|
| the load (`session/load.rs:211`) | rows sorted by `key_of` of `ModuleSource.file` | sorted by `name_of` of `ModuleSource.module_path` |
| the graph gate after load (`pkg.modules.doubled()`) | — | emits I4 naming both module paths (no `assert!`; load itself stays infallible) |
| an import site (`graph/program.rs:264`) | `modules.row_of_key(&stem)` | `modules.row_of_stem(&stem)` (calls `probes`) |
| a re-export walk (`module_tree.rs:244`, `:258`, `:277`) | `by_key.get(path.join("/"))` | `self.row_of_stem(&path.join("/"))` |
| a diagnostic, a host row, a capability key | `modules().key(m)`, `.segments(m)`, `files.key(m)` | `.name(m)`, `.name_segments(m)` |
| a module's file | `ModuleTree::record(m)` — 19 lines in 11 files under `crates/rut-compiler/src`, and `feature/hover/render.rs:294`, `:467` | `ModuleTree::module_path(m)` |
| the stem under a "path" word | `ns_module_path` (`pkg/bind.rs:1188`), `DepMod.file` (`pkg/scope/foreigns.rs:510`), `Stamp.mod_path` (`world/mod.rs:104`) — `fn module_path` (`pkg/exports.rs:921`) is already gone with `ModuleExports` in Phase 5 | `ns_name_segments` already dead, `DepMod.module_path`, `Stamp.module_name` |
| the editor | `tree.row_of_key(stem)`, `tree.key(id)`, a stamp's `mod_path` as the row → file door, `Stamp.module` as package, `Stamp::key_of`, `own_records`, prelude `mod_path` | `tree.row_of_stem(stem)`, `tree.name(id)` for labels and `tree.module_path(id)` for `file_of`, the stamp's `module_path`, `Stamp.package`, `Stamp::name_of` (`ModuleEdges::name_of`), `own_module_names`, prelude `module_name` |

**Substep 7a — the tree, the datum's spelling, and the compiler's readers.**
Scope: `crates/rut-compiler/src/{lib.rs, module_tree.rs, mods/**, session/{load,files,mod}.rs, graph/**, host.rs, keyed/**, link/**, pkg/**}`,
`crates/rut-compiler/tests/{module_tree_builder, stage_tree_gate, parsed_once, identity_load, public_face}.rs`,
`crates/rut-driver/{src/builtin.rs, src/pack/walk.rs, src/run/mount.rs,
src/program.rs, src/pack/dir.rs, tests/**}`,
`crates/rut-cli/tests/**`, `examples/05-todolist-web/{src/mount.rs, tests/**}` — for the
`ModuleSource` literals/reads and the driver's spellers of the datum.

1. `module_tree.rs` per the shape above: `Node.record`/`ModuleTree::record`
   → `module_path`; `by_key` → `by_module_path`; `row_of_stem` calls `ModuleEdges::probes`; `doubled`
   returned to the load and reported as I4 by the Phase-7 gate (the tree
   rekey now records doubles; Phase 6's gate had no I4). `ReexportTarget`
   unchanged (the specifier's normalized stem).
2. `ModuleSource.file` → `module_path` at its 32 struct literals
   (4 under `crates/*/src`: `mods/mod.rs:53`, `mods/edges.rs:365`,
   `rut-driver/src/builtin.rs:154`, and the editor literal
   `feature/check.rs:387` in substep 7b; 27 under `crates/*/tests` (31 grep
   lines less 4 `fn` signatures); 1
   workspace member `examples/05-todolist-web/src/mount.rs:84`) and all
   reads: `session/load.rs:211`, `:213`, `:217`;
   `session/files.rs:49` (`ModuleEdges::key_of(&f.file)` → `ModuleEdges::name_of(&f.module_path)`
   into the renamed `ModuleFile.name`); `rut-driver/src/builtin.rs:81`, `:84`;
   `rut-driver/src/program.rs:383`, `:431`; `rut-driver/src/pack/dir.rs:514`.
3. `ModuleEdges::key_of` becomes `name_of` (`mods/mod.rs:142`), same body,
   doc "THE module path → name law". No other bare `key_of` remains under
   `crates/rut-compiler/src` except `Types::key_of` (a type row's key). The
   `keyed/data.rs` registration renderer and `link/**` callers rename with
   it (`ModuleEdges::key_of` → `name_of`, `ModuleTree::segments` →
   `name_segments`), so acceptance 11's grep is empty.
4. `session/files.rs:49`: `ModuleFile` renames `key` to `name` (its cached
   module name stem) and computes it as `ModuleEdges::name_of(&f.module_path)`
   from the renamed source field; `PkgFiles::key` → `PkgFiles::name` (`:73-76`).
5. The rename at the name sites under `graph/`, `host.rs`, `pkg/` and
   `session/`: `.record(` reads (19 today, 18 once `graph/emit.rs` is gone)
   → `.module_path(`; `DepMod.file` → `module_path`; `add_row(file)` →
   `add_row(module_path)`. The editor's `Stamp.module`/`Stamp::key_of`/
   prelude `mod_path` renames are substep 7b.
   Do **not** look for `BoundDep.records`, `ns_module_path`, or
   `fn module_path`: they died in Phase 5.
6. `session/load.rs:211` sorts by `name_of`; the row assert's words
   (`:243`) say "name-ordered"; `Pkg::load` stays infallible and does not
   assert on `doubled()` for user input — `builder.build()` (`:247`) simply
   keeps the tree, and the graph gate reads `pkg.modules.doubled()` and emits
   the I4 diagnostic (with the gate's label/span) naming both module paths.
   `ModuleTree::doubled` supplies the text; no load signature gains a diag sink.
7. The driver's spellers of the datum say *module path*: `from_record`
   (`pack/walk.rs:477`, `run/mount.rs:39`), the closures' `record`
   (`pack/walk.rs:488`, `run/mount.rs:44`), `builtin.rs:150-153`.
8. Comments that say *record* for a file say *module path*:
   `module_tree.rs`, `mods/mod.rs`, `mods/edges.rs`, `session/load.rs`,
   `session/mod.rs`, `session/files.rs`; check that no surviving comment
   spells `.record(` as a module file: the comment sweep is part of this task
   (`rg` the listed files); no retired-phrase gate exists.
9. `stage_tree_gate.rs` does not grow: the retired-word lists were deleted in
   Phase 2; Phase 7 adds only active invariants (the gate keeps only active
   invariants — exact files/dirs, capsules, public face); renamed names have
   no alias. `PKG_FILES`/`STATE_FILES` unchanged unless files move.
   The `ModuleTreeBuilder` tests: `name_is_the_one_module_path_to_name_law`,
   `added_rows_answer_by_module_path` (includes `row_of_stem("layout")`,
   `row_of_stem("layout/grid")`, `row_of_stem("")`), the doubled test
   (`layout.rut` + `layout/index.rut` → two rows and `doubled() ==
   &[DoubledSpelling { name: "layout".into(), first: a1, second: a2 }]`,
   `row_of_stem("layout")` answers a1),
   `:147` reads `tree.name(ns)`; the 27 test literals `ModuleSource { text,
   file }` spell `module_path`; the stem-named tests in `mods.rs` rename
   (`collection_gathers_every_file_with_its_module_name`, etc.).

**Substep 7b — the editor.** Scope: `crates/rut-lsp/src/**`,
`crates/rut-lsp/tests/**`.

1. The seven `row_of_key` sites → `row_of_stem` (`feature/completion/paths.rs:382`,
   `feature/hover/render.rs:465`, `resolve/exports.rs:183`,
   `resolve/mods.rs:173`, `resolve/scope.rs:277`, `:614`,
   `resolve/walk.rs:133`); `PkgTree::row_of_key` → `row_of_stem`.
2. `PkgTree::of` files each stamp through `row_of_module_path`
   (`resolve/mods.rs:129-142`, not the stem door); `matches_mod` (`:45-56`,
   `find_mod` `:63`) compares `stamp.module_path` (the row identity), never
   `stamp.module_name`, and `file_of` passes `tree.module_path(id)` so two
   doubled rows (`layout.rut`, `layout/index.rut`) map to their own files;
   a flat `module_path: None` shape matches only the root row. `label`
   (`:183-189`) still reads `tree.name(id)` (the name-only door).
3. `own_records` (`resolve/mods.rs:378-413`) → `own_module_names`; the
   completion offer builds the tree from the package's stamped files and
   flags the rows `doubled()` names (`feature/completion/specifier.rs:41`
   calls the stamped-file tree, not "the file it holds").
4. `Stamp.record` → `Stamp.module_path`; `Stamp.mod_path` →
   `Stamp.module_name`; `Stamp.module` → `Stamp.package`; `Stamp::key_of` →
   `Stamp::name_of` (`world/mod.rs:101`, `:104`, `:110`); the constructor's
   parameter (`:129`, `:143`), `check.rs`'s field (`:64`) and its
   `mod_path`/`doc_mod_path` → `module_name`/`doc_module_name`
   (`:136`, `:153`), `record_of` → `module_path_of`
   (`resolve/scope.rs:212`), `session.rs`'s `index_dep_at` parameter
   (`:188`), `load/dep_walk.rs:306`, `feature/hover/render.rs:294`,
   `:458-467`, `feature/completion/paths.rs:380`, `feature/analysis.rs:244`,
   `feature/completion/auto_import.rs:102`, `resolve/walk.rs:441`,
   `load/prelude.rs:76`, `:85`, `:112`, the locals of
   `resolve/{mods,walk,exports}.rs`, and the one `ModuleSource` literal
   (`feature/check.rs:387`). Tests: `tests/deps.rs:638` →
   `module_name_stamps_spell_the_tree`, `tests/common/mod.rs:948-952` binds
   `module_name`.

**Substep 7c — the law's text.** Scope: `AGENTS.md`, `docs/src/reference/modules-and-visibility.md`, `docs/src/reference/compiler.md`, `docs/src/reference/compilation-model.md`, `docs/src/reference/glossary.md`, `docs/src/reference/dependency-kinds.md`, `docs/src/reference/embedding.md`, `docs/src/reference/async.md` (its `:208` generic-law sentence only).

1. The node law (`:205-208`): a module is a FILE keyed by its module path;
   the stem of that path is its NAME (`ModuleEdges::name_of`), derived when
   source spells one and never a row's identity; `add_row` records the
   doubled spelling; the only stem door is `row_of_stem` through
   `ModuleEdges::probes`.
2. `:377` and `:577` sort by `name_of(module_path)`; `:385` names
   `ModuleEdges::name_of` the one module path → name law; `:399` adds that
   `add_row` records the doubled spelling beside the specifier's refusal.
3. The word: `:205`, `:293`, `:375` (`ModuleSource { text, module_path }`),
   `:385`, `:604`, `:609` ("the record's stem" -> "the module path's stem"),
   `:1010` ("the RECORD the scan pushes" -> "the module path the
   scan pushes") say *module path* where they say *record* for a file. The
   other senses of *record* — the one-record law, a plain data struct, a
   record literal — do not move. Add the keyed-package law's
   final text here (the key algebra, the compiled data, the stage table,
   the Linker, the template closure, the host/engine keys, the module law's
   sentence): this plan deletes itself after this phase, so the law must
   live in AGENTS.md and the book by then.
4. **Supersede the old laws explicitly:** delete/rewrite AGENTS.md's final-id law, collected-program law, generic law's parked-scope sentence, stage-capsule list (`Emitter`, `ProgramBuild`, `GraphWalk`, `FnCompiler` fields), package-pipeline stage list and stage-tree inventory (with its `mono` the instantiation-queue driver — `mono::drain` dies, the queue with it), the scope-types-build law's sentence that the walk owns one `Types` and one `ProgramBuild` and its "one chain: `FnScope`, then `PkgScope::lookup`" (per-compile tables and the `Frames` chain replace them), the reserved-NAME law's "The word `mount` stays retired in the compiler (`word_gate` holds it)" (`word_gate.rs` is deleted), the `MintedExports` spelling (renamed `MintRows`), the filed-node law's `InPkg<T>` sentence (`:109`), the parsed-once law's "two compiles intern at once" (`:589`), Law 6's "the label rendered once from the parts' labels" in `TypeComposing` (`:459` — it moves to `keyed/label.rs`) and "capture cells ... keep `push`" (`:467` — the plan interns `CaptureCell` rows), the rest of the generic law — the ask through `emit`/`instantiate`, "Two compiles are alive at once", the word `Instantiation` (`:411-425`) — and `generic_check::check` as a door-name example (`:515`, `:631`, replaced by `templates::typecheck`), and the finished-program law's "whose one production caller is the walk's `Emitter::finish`" (`:727-728` — the Linker's `link` calls `Program::finish`); add the keyed-package law, typed-IR/lowering rules, stage table and new capsule/tree lists; add acceptance greps forbidding `final-id law`, `GraphWalk`, `ProgramBuild`, `Emitter`, `beside its owner` across `AGENTS.md` and all `docs/src` pages (including `async.md:208`), and the compiler-sense phrases `parked name world`, `parked scope`, `parked on the node` in `AGENTS.md`, `compiler.md`, `compilation-model.md`, `glossary.md`, `dependency-kinds.md`, `embedding.md` — never a bare `parked`, so runtime timer/event-loop “parked” prose in async/VM pages is untouched; rewrite the instantiation definitions in `glossary.md:14`, `dependency-kinds.md:157`, `embedding.md:309` and `async.md:208` (a template specialization is lowered into the program once per instantiation, not "emitted beside its owner").
5. The book's one sentence (`:76-78`) reads "A module's identity is its
   module path under `src/`"; its gates are `mdbook build docs` and
   `node scripts/deploy.cjs --book --dry-run`.

**Pins.** `crates/rut-compiler/tests/module_tree_builder.rs:11-17` becomes
`name_is_the_one_module_path_to_name_law`; `:20-35` becomes
`added_rows_answer_by_module_path` (plus `row_of_stem("layout")`,
`row_of_stem("layout/grid")`, `row_of_stem("")`); `:39-43` flips to the
doubled two-row result; `:147` reads `tree.name(ns)`; the 27 test literals
spell `module_path`; the names that spell the stem a path follow
(`crates/rut-driver/tests/mods.rs:411`, `:2122`, `:2246`, `:495`); unchanged
and still green: `crates/rut-cli/tests/own_package_uses.rs:227-254`,
`crates/rut-driver/tests/specifiers.rs`, the nine `compile_bytes.rs`
digests.

**Judge.** Every existing test passes; the nine digests and every diagnostic
text are unchanged; the two greps of acceptance 13 are empty; `I4` names
both module paths on a staged double; completion tests pass with the
stamped-file tree.

**The closing act — this plan is removed.** After the last phase's gates
are green and its plan-alignment review has run, the same change — or the
commit right after it — deletes `keyed-package-law.md` from the repository
root. The law's text lives in `AGENTS.md` (the keyed-package law, the
typed-IR and lowering rules, the stage table, the stage-capsule list, the
stage-tree inventory, the module law's sentence) and the book
(`docs/src/reference/compiler.md`, `compilation-model.md`, the modules
pages). The plan stays reachable in history (the last commit that carried
`keyed-package-law.md`); no second copy is kept anywhere.

---

## Gates

At the end of every phase, from the repository root:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo clippy -p rut-lsp -p rut-wasm --target wasm32-unknown-unknown --all-targets
```

Only the tests each phase touches — never the full workspace suite:

Part I's tests — only these:

```sh
cargo nextest run -p rut-compiler --test capsule_gate --test body_home_gate   # every phase
cargo nextest run -p rut-driver                       # Phase A1: every suite is the differential
cargo nextest run -p rut-vm                           # Phase A1: frames are real again
cargo nextest run -p rut-cli --test book_blocks  # Phase A1
cargo nextest run -p todolist -p sort -p digests -p plugin -p todolist-web -p rgh  # Phase A1: the examples
cargo nextest run -p rut-driver --test compile_bytes --test call_abi \
    --test if_expr --test block_tails --test async_basics                      # Phase A2
cargo nextest run -p rut-driver --test scope_roots --test record_literals \
    --test field_laws --test modules                                           # Phase A3
```

Part II's tests — only these:

```sh
cargo nextest run -p rut-compiler                      # gate suites re-pinned by the phase
cargo nextest run -p rut-compiler --test keyed_keys    # Phase 1
cargo nextest run -p rut-compiler --test typed_vocab --test typed_ir   # Phase 2
cargo nextest run -p rut-compiler --test keyed_law     # Phase 5 contract/source gates
cargo nextest run -p rut-driver --test compile_bytes --test final_id_falsifiers
cargo nextest run -p rut-driver --test typed_ir        # Phase 2
cargo nextest run -p rut-driver                        # Phases 2–5: every suite is the differential
cargo nextest run -p rut-driver --test one_body        # Phase 5
cargo nextest run -p rut-vm                            # Phases 4 and 5: results do not move (Phase 5 re-pins the `Emitter::finish` comments)
cargo nextest run -p rut-driver --test keyed_link      # Phases 5, 6 and 7
cargo nextest run -p rut-driver --test record_literals --test field_laws --test dead_code_checked   # Phase 5 field initializers + all-root diagnostics
cargo nextest run -p rut-ir --test type_sites --test surface_audit --test types --test id --test eq   # Phase 5
cargo nextest run -p rut-driver --test templates --test specialization_order   # Phase 5 Part B (the rename lands with the templates)
cargo nextest run -p rut-driver --test modules --test dep_dedup --test specifiers  # Phase 6 (and specifiers in Phase 7)
cargo nextest run -p rut-compiler --test module_tree_builder --test stage_tree_gate # Phase 7
cargo nextest run -p rut-lsp                           # Phases 5 and 7 (Phase 5 edits `resolve/ty_infer.rs` and `tests/hover.rs:543-546` — the const law)
cargo nextest run -p rut-driver --test modules --test specifiers   # Phase 7
cargo nextest run -p rut-driver                        # Phase 7: the ModuleSource literals touch 20 suites
cargo nextest run -p rut-cli --test own_package_uses --test member_values   # Phase 7
cargo nextest run -p todolist-web                            # Phase 7 (examples/05-todolist-web mount)
```

Phases 2–5 additionally run the examples' suites and the book
blocks, because their judge is "every body compiles both ways equally" and
"the results do not move":

```sh
cargo nextest run -p rut-cli --test book_blocks
cargo nextest run -p todolist -p sort -p digests -p plugin -p todolist-web -p rgh   # the examples
```

`mdbook build docs` after any book edit — Phases 5, 6 and 7 edit pages — and
`node scripts/deploy.cjs --book --dry-run`, the book lane's own gate. No
phase moves the lexer, the parser, `rut-lsp-wasm` or the grammar, so the
wasm release lane is not triggered. Phase 7 edits `rut-lsp`'s core without
moving a behaviour; the shipped wasm is not refreshed.

---

## Out of scope

- **Parallel compilation.** K1 permits it — packages are independent
  functions over data — and nothing schedules it.
- **Reintroducing the free-function inliner.** It is a later plan; when it
  comes it obeys amendment decision 1 (an inlinee is a root frame of its own, entered
  inside `in_module`), keeps the three Phase A1 tests of `scope_roots.rs`
  green, and owns the `stack_trace.rs` and `compile_bytes.rs` pins Phase A1
  re-pins.
- **One constructor body per struct** (a single `FuncCode` for all its
  initializers). The model fixes who owns the initializer — the struct — not
  how many bodies spell it; one body per initializer is the smaller change.
- **Carrying initializers across packages in Part I.** The refusal at
  `record.rs:150-153` stays; the keyed plan is where they cross (as bodies).
- **`try_inline_method` is not replaced**; method inlining is not introduced.
- **The `async { }` block's two-pass answer inference; `Derived`; K18's
  stored label** (the compiled data keeps no binding names for plain bodies,
  so a cell's label cannot be derived).
- **A child frame on the fused walk.** Ancestor lookup between a lambda and
  its parent needs the walk to know a binding's ancestry before it orders the
  child's parameters; that is the typed IR. Part I lands the root half only.
- **A compile cache, bytes on disk, or any encoding of `PkgCompiledData`.**
  The compiled data is self-contained (the author's decision); it is not
  written anywhere.
- **Tree shaking.** Bodies that nothing references ship, as dead private
  functions ship today. The Linker sees every reference, so a later pass can
  drop the unreachable ones (default decision 17).
- **The import-cycle law.** The landed file-is-the-module law already
  refuses an import cycle between files (G7); this plan does not touch it
  except to move its diagnostic into the gate table. The module tree phase
  re-keys the rows and leaves the refusal as it landed.
- **Separate compilation.** A consumer still reads its dependency's
  declarations through data placed by key; a compiler in which a package
  compiles without its dependencies present is a later plan.
- **Lifting the sibling rule** (two modules may not each declare
  `function dup`). `NodeKey` carries the module, so the rule loses its
  mechanism — a language change, not this plan's.
- **Merging the two root bands into one.** The seam's read half moves; the
  bands keep their order so each package's body order does not move.
- **The optimizer.** `pkg/body/opt/**` moves to `pkg/lower/opt/` unchanged;
  its passes, their order and their budgets are not redesigned.
- **The VM's tables**, beyond the proof's new sites. `Program`'s shape is
  the contract; the machine boots it as-is.
- **A per-function package tag.** No VM reader needs one (§Measured M12).
  Template `pos` is owner-resolved and template diagnostics carry an
  `OwnedDiag` owner; a specialized body's `FuncCode.spans` carry the
  owner's module file key and are not looked up in the consumer's files.
- **The embedder's registration spelling.** `pkg::net::connect` stays as the
  book and the VM's registry spell it; this plan stops keying by it and
  renders it from the key (§Keys).
- **The fixed-prefix constructor name.** `TypeKey::Fixed` keeps its name
  and meaning; the plan only seeds `Keys` for it.
- **The other senses of *record*.** `struct` is the one-record law's record
  (`pkg/body/record.rs`, "a record literal"); a plain data struct may be
  called a record. `PkgCompiledData` is **the compiled data**, never "the
  record".
- **Human acts.** Nothing is published, deployed or version-bumped; the
  std's surface does not move (the one-launcher change at `31583f0e` is
  already landed); the demo's wasm copy is not refreshed.

---

## Measured facts (read-only surveys, first re-cited on `31583f0e`, refactor-touched lines re-read on `04e3741d`)

Seven read-only survey passes read the compiler whole; their load-bearing
lines and counts are below, re-read on the landed tree (`31583f0e`; lines
and facts touched by the `04e3741d` refactors re-cited above).

### M14 — the surface a new IR must cover

- Expressions the body compiler dispatches on — the 25 `ExprRef` variants
  (`crates/rut-ast/src/ast/expr/mod.rs`): Block Lit Path Self Call Method
  Field Index Assert Unary Binary Assign Lambda FStr Record Tuple ArrayLit
  ArrayRepeat WhenExpr If Await AsyncBlock Typeid Cast Error.
- Statements — the 11 arms of `compile_stmt`
  (`crates/rut-compiler/src/pkg/body/stmt.rs`): Let If While ForOf ForC
  Return When Break Continue Expr Error.
- Size of `pkg/body/`: 21,512 lines — top level 11,534, `call/` 6,691,
  `asyncfn/` 597, `opt/` 1,788, `intrinsic/` 902; 55 files.

### M1 — the deferral table (the closed set of decisions that need the concrete `T`)

**The placeholder.** `Types::param_placeholder` mints one `Param` row —
today's `TyKind::Param`; its key in this plan is `TypeKey::GenericParam` —
per (declaration, parameter) (`pkg/state/types.rs:65-83`). `Param` has no arm of
its own anywhere and falls into the catch-alls: `repr_of(#T) = Ref`,
`is_ref(#T) = true`, `elem_of → Plain(Ref)`, `eq_law_of → Ref`
(`crates/rut-ir/src/types/table.rs:65-96`, `types/eq.rs:51-62`). So today's
placeholder compile lowers a `T`-typed move to `MovRef`
(`pkg/body/code.rs:226-227`) and everything else on a bare `#T` to a
`ConstRaw { 0 }` stub through `defer_value` (`pkg/body/widen.rs:34-38`). A
member call on `#T` becomes a direct `Call` to a bodyless stub
(`mint_member_stub`, `pkg/sink.rs:278-303`; lanes `pkg/body/call/placeholder.rs:76,178,219`,
`call/trait_static.rs:83`); a generic callee whose arguments mention a
parameter gets a keyless slot (`reserve_scratch`, `pkg/sink.rs:202-220`;
`body/member.rs:64`, `call/foreign_generic.rs:196`,
`call/trait_static.rs:496`, `call/foreign_struct.rs:358`).

**What the placeholder compile bakes wrong** (why that code is not a
template): capture promotion is always on for an assigned, captured `T`
local, and it changes the lambda's parameter list
(`pkg/body/capture.rs:103-108`); an unsuffixed literal in a `T` position
becomes `i32` (`body/lit.rs:255`); an else-arm merge move is emitted only
when the arm types agree, which a placeholder pair never is
(`body/block.rs:209`, `:385`); `for (x of t)` with `t: #T` is assumed to be
an array of `#T` (`body/loop.rs:288-291`); a lambda in a `#T` position gets
no parameter hints (`body/closure.rs:16-19`, `:30-34`); a union-bound
member's return is the first member's (`call/placeholder.rs:136-168`); an
intrinsic host thunk's signature is keyed by name only
(`body/intrinsic/api.rs:181-190`).

**The closed set.** `in` = the type facts needed; `out` = what is picked.

| # | decision | in | out | sites |
|---|---|---|---|---|
| D1 | move kind | `repr_of(T)` | `Mov` ∣ `MovRef` | `body/code.rs:226` ← `block.rs:85,161,210,233,324,386,409,423`, `fn_scope.rs:390,421`, `when.rs:107,138`, `stmt.rs:295` |
| D2 | field-slot repr | `repr_of(field ty)` | `GetF/SetF.repr` | `body/tyenv.rs:312`, `assign.rs:116,620,632,655`, `call/field.rs:59`, `path.rs:301`, `block.rs:519`, `loop.rs:394`, `fn_scope.rs:383,410`, `asyncfn/block.rs:323` |
| D3 | element repr | `elem_of(elem)` | `ArrGet/ArrSet.repr` | `body/slice.rs:145,217`, `lit.rs:149` |
| D4 | `==` law | `eq_law_of` | `EqI` ∣ `EqF` ∣ `StrCmp` ∣ `ArrayCmp` ∣ `RefEq` ∣ `OptCmp` ∣ chain | `body/ops.rs:25-32`, `:263-317`, `when.rs:419-421` |
| D5 | numeric family, width, signedness | `Prim(p)` | the `*I`/`*F` families, `Conv`, const bits, **the branch layout of checked/saturating expansions**, the float `Nat` | `body/ops.rs:321-422`, `assign.rs:675-754`, `expr.rs:459-471`, `:514-546`, `intrinsic.rs:83-478`, `call/builtin.rs:518-572` |
| D6 | literal typing | the expected type | register type, `ConstRaw.bits` | `body/lit.rs:220-313` |
| D7 | type-id operands | the substituted type, maybe a fresh row | `ty:` on the 13 carriers, `ConstValue::Type`, capture-cell rows | `body/expr.rs:58,254,315`, `code.rs:206`, `lit.rs:71,119`, `record.rs:203,374,426`, `assign.rs:438,499`, `call/builtin.rs:71,195`, `call/static.rs:248`, `loop.rs:272,330`, `intrinsic.rs:467`, `call/path.rs:384,429`, `call/foreign.rs:210`, `fn_scope.rs:272,355`, `capture.rs:125`, `intrinsic/api.rs:178,258`, `asyncfn/block.rs:315` |
| D8 | call target | the concrete receiver and args | the callee's key: a member instantiation, a generic per args, a lambda per enclosing substitution, an engine mint per answer type | `call/placeholder.rs:76,178,219`, `call/trait_static.rs:83,196,496`, `member.rs:64,79`, `call/method.rs:357`, `call/free.rs:314`, `call/inherent.rs:310-315` (base `inline.rs:343-348`), `call/static.rs:640,810`, `call/foreign_generic.rs:196`, `call/foreign_struct.rs:358`, `closure.rs:126`, `call/foreign.rs:112,135`, `intrinsic/api.rs:139` |
| D9 | dispatch form by receiver kind | `kind(T)`, intrinsic, carried, instantiated | intrinsic inline ∣ builtin `CallNat` ∣ sequence ∣ inherent `Call` ∣ `CallI` ∣ `CallFn` ∣ refuse | `call/method.rs:49-142`, `call/dispatch.rs:35,69`, `call/builtin.rs:108-116`, `slice.rs:49-65`, `expr.rs:355,398`, `loop.rs:266,286`, `intrinsic.rs:115` |
| D10 | devirtualization | a binding's single origin and the member on it | direct `Call` ∣ `CallI` | `call/trait_static.rs:598-704`; origins at `stmt.rs:121-136`, `assign.rs:243-250`, `call/free.rs:268-281` |
| D11 | emit or not on a head | `kind(T)` | an op ∣ nothing | `call/field.rs:32`, `path.rs:254`, `assign.rs:73,124,314,537`, `expr.rs:346,440,509`, `call/dispatch.rs:27,61`, `tyenv.rs:327`, `ops.rs:330,366,399`, `assign.rs:730`, `when.rs:397`, `loop.rs:373`, `fstr.rs:143` |
| D12 | compile-time folds on type identity | the substituted types | `ConstRaw` and a pruned arm ∣ a runtime compare | `ops.rs:246-262`, `call/path.rs:17-49`, `call/qualified.rs:263`; consumed `block.rs:125,275`, `stmt.rs:230` |
| D13 | capture promotion | per amendment decision 7, over the body's IR tree | a cell-backed binding ∣ a plain register | `lower/frame.rs`, `lower/lambda.rs` |
| D14 | merge shape | whether the arm types agree | the merge move ∣ none | `block.rs:209`, `:385` |
| D15 | loop family | `slice_info` ∣ `Map` | map ∣ str ∣ bytes ∣ array loop | `loop.rs:266-370` |
| D17 | optimizer rewrites | op variants, baked reprs, the disposal set | elide ∣ fuse ∣ `OptValue→OptRaw` ∣ SROA | `opt/peephole.rs:111`, `opt/copy_fwd.rs:58`, `opt/fuse.rs:72-94`, `opt/prim.rs:79-171`, `opt/sroa.rs:146,171,373,486` |
| D18 | async block/await | the ancestor `LocalRef`s' substituted types, `Future<T>` element, call shape | the block's cold `MakeFuture`/`await` `Op::Await`/`HostFuture` sequence (no frame/weave) | `asyncfn/block.rs:1-285`, `asyncfn/call.rs:1-48`, `asyncfn/await.rs:1-20`, `asyncfn/host.rs:52-173` |
| D19 | releases | `is_ref` of every register type | derived by `Program::finish` — `regs` must be substituted first | `crates/rut-ir/src/program/finish.rs:18-55` |
| D20 | verdicts to re-run | the concrete types | equal-width, formattable, when-exhaustive, arm agreement, for-of destructure, map key, union capability, intrinsic literal ban, bound admission | `ops.rs:213`, `fstr.rs:178`, `when.rs:236`, `block.rs:191,366`, `loop.rs:128`, `call/static.rs:196`, `call/field.rs:209`, `record.rs:59`, `widen.rs:64,152`, `call/free.rs:207` |

**Counts.** 128 rows in the survey's table — a row is one site or a group
of sites: 97 DEFERRED (a bare head 35, a call target or origin 15, a nested
operand 12, a type-id operand 10, a structural change 10, a fold 8, a verdict
7), 14 template-time (field indices, `Fn`-typed calls, interface slots under
a bound, the for-of loop var), 12 with no parameter reachable (async
functions and methods, host rows, codec, str/bytes members), and 5 mechanics
rows (the optimizer's passes and the placeholder facts).

**Settled by reading (`31583f0e`):** under the parked-stack law an async
body is an ordinary function/block body: an `async function`/method and an
`async { }` block are compiled by the normal body walk into typed IR
(`asyncfn/mod.rs:1-8`, `asyncfn/block.rs:168-285`), so a generic async
declaration/block specializes per enclosing substitution like any other
body (no frame/weave empty-env lane remains). `Op::MakeFuture`/
`MakeFutureI` target the callee's ordinary body fid and `Op::Await` is one
op (`asyncfn/call.rs:17-68`, `asyncfn/await.rs:24-32`); a host async call
emits `Call` on `__start` plus `Op::HostFuture` (`asyncfn/host.rs:58-173`). A
type argument MAY be `?T`, `nil` or an interface object: no lane refuses the
kind — the spelled lane checks arity, then resolves each argument
(`pkg/state/types.rs:810-829`); `instantiate_local` runs only bound and
map-key admission (`pkg/resolve/inst.rs:362-469`); `unify_generic_val` binds
a bare parameter to whatever the argument is (`body/generic.rs:173-196`).

### M2 — where a type row enters, and how it is keyed

- Two doors append rows and they are the compiler's only callers of the
  table's: `Types::intern_row` (dedups on `(name.id, inst, kind)`,
  `crates/rut-ir/src/types/table.rs:103-110`) and `Types::push_row` (never,
  `:116-119`), both at `pkg/state/mod.rs:450`, `:460`. A third door patches in
  place and bypasses both: `Types::row_mut` (`pkg/state/mod.rs:440`).
  **A key is recorded at exactly the three row-creating doors
  (`intern_row`, `push_row`, `reserve_key`); `reserve_key` allocates the
  placeholder row and records both `Keys` directions before children;
  `row_mut` patches a reserved kind and changes no key.** `Types::new()` seeds `Keys` with both shapes: `Fixed(id) <-> id` for non-optional boot rows and `Opt(Fixed(e)) <-> opt_row(e)` for optional boot rows.
- `intern_row` sites: `pkg/state/composing.rs:120,137,157,167,180,203,232`
  (`[T]`, map, fn type, interface object, non-crossing `?T`, tuple, `Future`);
  `pkg/resolve/inst.rs:327` (the check's scratch instantiation), `:394`
  (a generic instantiation, `{ name: "X<..>", inst: Some { base, args },
  Struct { fields: [] } }`, fields patched at `:458`);
  `pkg/declare/collect.rs:487` (a declared enum, whole), `:533` (a declared
  struct, an EMPTY placeholder, fields patched at `:648` for the generic
  template and `:694` for a plain one);
  `pkg/body/call/trait_static.rs:404-408` (`respell_self`, keeps name and inst).
- `push_row` sites — all package-private rows: the `Param` row
  (`pkg/state/types.rs:76`, memo `param_rows`) and capture cells
  (`body/capture.rs:125`, no memo, a per-capsule counter). `Future<T>` is a
  structural `TyKind::Future` row composed through `TypeComposing::future`
  (`pkg/state/composing.rs:104-110`), not a push_row per async site; no async
  frame/checkpoint rows exist.
- A crossing `?T` mints no row: its key stays `Opt(Fixed(e))`, and
  `Types::place` answers the boot row through `opt_row`
  (`crates/rut-ir/src/types/boot.rs:151-161`); `opt_row` is placement, not
  key canonicalization.

### M3 — declared types across packages are inconsistent today

A struct is interned with empty fields and patched afterwards, so two
packages that each declare `struct Pair { a: i32 }` get two rows with equal
`(name.id, inst, kind)` — the second placeholder misses against the first
package's patched row — while a field-less `struct Pair {}`, every
same-member enum, and a field-less generic share one row. Name-keyed reads
(`TypeTable::id_of_name`) answer the first. No test pins either outcome;
the only same-name gate is intra-package (`pkg/scope/names.rs:174-200`).
A key per declaration makes every declared type one row per declaration.

### M4 — the type asks: the consumer can lay the row from data

- The two asks — `pkg/resolve/inst.rs:216` (a foreign generic) and `:264`
  (`instantiate_foreign_template`, a foreign template in hand) — reach
  `Emitter::instantiate` (`graph/emit.rs:75-137`) (`Future<T>` is no ask: the
  resolver composes `TyKind::Future` structurally, `pkg/state/types.rs:766-780`),
  which runs `instantiate_local`
  (`pkg/resolve/inst.rs:362-469`) in the owner's parked scope. That reads:
  `scope.find_data`, the declaration's file, `decl.ty` as `inst.base`,
  `decl.generics`, `decl.impls` substituted then `record_impl`,
  `decl.requires` → `admit_bounds` (`:427`), and the AST's field list — each
  field's type re-resolved plus its name, visibility, const and static flags
  (`:428-456`) — and the hidden field for an intrinsic linkage (`:457`).
- **The tree already lays such a row without the owner**:
  `scratch_foreign_inst` (`pkg/resolve/inst.rs:288-355`) reads the template
  row's fields, builds the environment with `carried_subst_env`
  (`pkg/state/types.rs:188-212`), substitutes each field with
  `subst_template_ty` (`inst.rs:638-736`) and interns.
- **What the data must therefore carry for a declared type:** the fields
  under placeholders (name, visibility, const, and a type whose leaves are
  parameter positions); the parameters in order; linkage and the capability
  key; the `implements` list as interface expressions plus each interface's
  own record; the `requires` bounds (not exported today); the inherent
  members' signatures (`ExportedMethod`, `crates/rut-ir/src/program/exports.rs:159-180`).
- **A latent gap, confirmed:** after a successful ask the block that would
  run `record_intrinsic` and `check_map_field_keys`
  (`pkg/resolve/inst.rs:224-236`) is dead, because every row the emitter
  answers is already routed (`routed`, `pkg/state/mod.rs:433`) — a
  memo hit (`graph/emit.rs:96-98`) or the row `instantiate_local` just
  laid, where the memo's only writer `record_inst` sits beside
  `record_inst_data` (`pkg/resolve/inst.rs:402-403`) — while the owner's
  `admit = false` run (`graph/emit.rs:120`) skips its own
  `check_map_field_keys` (`pkg/resolve/inst.rs:461-467`) and marks nothing.

### M5 — what binding reads, and how types cross today

- Nothing is carried or re-spelled: `LinkedDep::ty_of` returns the row id
  verbatim (`pkg/bind.rs:154-156`); the "the link rebases it" comments are
  stale (`pkg/state/types.rs:947-949`, `:984-985`).
- Lanes and the fields each reads: interfaces (`:226-284`: name id,
  descriptor id, generics), functions (`:329-442`: every `ExportedFn`
  field), generic functions (`:448-514`: every field), constants
  (`:527-554`), types (`:558-719`: name id, module, row, impls, is_generic,
  params, owner, gated, linkage — plus two reads of the shared table for
  enum members and interface ids), inherents (`:730-767`), dep modules
  (`:780-1225`).
- The binding rows (`pkg/scope/foreigns.rs`): `ForeignFn { name, func: u32,
  params, ret, is_async, host, type_params, is_intrinsic }` (`:472-488`),
  `ForeignGenericFn { name, owner, decl_module, params, args, ret, is_intrinsic,
  is_async }` (`:555-564`),
  `ForeignGeneric { owner, params, template: TypeId }` (`:457-467`),
  `ForeignIface { id: u32, generics }` (`:531-535`), `ForeignInherent {
  target: TypeId, methods: Vec<ExportedMethod>, is_intrinsic }`
  (`:544-553`), `DepMod` (`:495-524`).

### M6 — interfaces, slots, and the dispatch rows

- A descriptor enters through `push_iface` (id = `ifaces.len()`,
  `pkg/state/mod.rs:296`) from five sites: a declared non-generic
  interface (`pkg/declare/collect.rs:773`, filled at `:885`), a local
  generic instantiation (`pkg/resolve/inst.rs:113`), a substituted one
  (`:590`) and a foreign one (`pkg/resolve/ty.rs:78`); `Future<elem>` is the
  structural `TyKind::Future { elem }` row (`pkg/state/types.rs:766-780`,
  `:1692-1696`). Keys: `iface_inst` on `(base descriptor id, args)`
  (`state/mod.rs:66`), with the reserved base `IFACE_DECL_BASE` (`:51`); no
  `FUTURE_BASE` interface descriptor exists.
- **A slot is a position in the final table** — a running sum of method
  counts (`iface_slot`, `pkg/state/types.rs:1465-1476`) — baked at body
  compile time into `Op::CallI { slot }` (`call/trait_static.rs:572`) and the
  vtable fills (`pkg/mono.rs:211,281,294`). It is correct for an early package only
  because the one descriptor table is append-only and method counts are
  fixed before any body compiles; nothing asserts that.
- Dispatch rows: `record_impl` (`state/mod.rs:409`), `fill_vtable`
  (`:480`; written at `pkg/mono.rs:281,294`), and `set_disposal`
  (`:494`; `pkg/mono.rs:323`); no async-row/yield-slot dispatch exists
  under the parked-stack law.

### M7 — how the program is assembled, and what the VM relies on

- `Emitter::finish` (`graph/emit.rs:575-697`), in order: grow every
  vtable row to the total slot count (`:593-594`); sort and dedup the
  declared pairs (`:597`); derive the `iface_slots` table (`:603`); move the
  tables out (`:605`); build `Program` (`:606-625`); the declared-fill check
  (`:632-675`); `unsettled_id` (`:680`); `Program::finish()` (`:692`).
- `Program::finish` (`crates/rut-ir/src/program/finish.rs:18-64`) derives
  four tables from the rows and the bodies and requires both final.
- **Boot ids are load-bearing**: the VM compares program type ids with the
  boot constants throughout (`crates/rut-vm/src/heap/map.rs:60-76`,
  `engine/vm.rs:193,217`, `engine/threaded/map.rs:25,50`,
  `host/handler.rs:94-227`, `host/ret.rs:175-362`, …).
- **Names are load-bearing**: the VM finds rows by name id
  (`engine/disposal.rs:52`, `host/reflect/value.rs:12-53`). The session's
  one interner stays.
- The VM reads a vtable row by direct index and panics on a hole
  (`engine/threaded/call.rs:174`); `type_impls` is binary-searched and must
  stay sorted (`host/reflect/value.rs:382-385`).
- `compile_bytes.rs` pins function order, count, register type ids and op
  operands (`:347-412`); it does not print the type table, vtables,
  interfaces, constants or offers.

### M8 — `Op` and its hand-written lists

- `#[derive(Clone, Debug, PartialEq)]`, no `repr`; 74 real variants (73
  with named fields and a bare `LoopHead`) plus the `Pad` pin; a 24-byte
  size assertion (`crates/rut-ir/src/ops/op.rs:5-7`, `:502`, `:510-513`,
  `:553`).
- Per-variant hand-written sites: the enum; `op_table!`'s 74 tag rows,
  which spell `Op::` patterns (`ops/table.rs:28-101`); `Op::map_type_ids`
  (`program/walk.rs:121-259`); `argv_span` (`op.rs:521-546`);
  `def_use`/`dst_slot`/`replace_reads` (`pkg/body/opt/def_use.rs`);
  the dump printer (`dump.rs:44-289`). Id-bearing operands are
  distinguished only by field name: `func` (`Call`, `MakeClosure`, `MakeFuture`), `slot`
  (`CallI`, `MakeFutureI`), `poll`/`take`/`cancel` (`HostFuture`), `k`, `argv_off`,
  `table_off`, `field` and `member` are all `u32`.
- No `const` or `static` of `Op`, no encoding of ops; the VM dispatches on
  tags and needs nothing from the typed IR. `#[allow(dead_code)]` is
  refused under `crates/rut-compiler/src` (`tests/capsule_gate.rs:176`).

### M9 — the emitter and the optimizer

- `Code` (`pkg/body/code.rs:72-99`): a typed register file, an op buffer
  that only `emit` touches (`:74`, `:243-253`), one span per op
  (`:244-246`), deduplicated argument pools, a label table with fixups,
  frame-slot fixups, and two peephole tails.
- `finish` (`:361-419`): resolve labels → SROA → peephole (copy-forward,
  fuse, primitive-opt) → resolve positions through the package's own files
  → `FuncCode` → place. The passes read laid rows and baked reprs; none
  reads a call target, a slot, a constant index or a field index. They run
  on every body, the placeholder compile included.
- 257 `emit(` sites in 42 files.

### M10 — the sink, and how a call gets its target

- A body's id: `ensure_inst` (`pkg/mono.rs:21-64`) reserves a slot, queues
  the body, and writes the body index for a declared body. `drain`
  (`:113-153`) compiles the queue.
- A local call: `ensure_inst(FnKey::Free | Method)` → `Op::Call { func }`
  (`call/free.rs:309-330`, `call/trait_static.rs:190-214`).
- A foreign call: `ForeignFn.func`, read straight into `Op::Call`
  (`call/foreign.rs:238-246`, `call/qualified.rs:402-410`) or
  `MakeClosure` (`body/fn_value.rs:515`; a local host row's function value at
  `:415`). A second `ForeignFn { func: f.fid }` is built at
  `pkg/bind.rs:945-954`.
- A generic callee: a placeholder argument → `reserve_scratch`; otherwise
  the ask (`call/foreign_generic.rs:189-223`,
  `call/foreign_struct.rs:341-374`).
- An interface call: the slot from `iface_slot` → `Op::CallI`
  (`call/trait_static.rs:571-579`).

### M11 — lambdas, the compiler, substitution

- **Lambdas are legal inside generic functions** and are typed and lowered
  when their parent's walk reaches their node — once per enclosing
  substitution by construction; no `Inst` is queued for a lambda or an
  `async { }` block. The doc at `pkg/state/mono.rs:15-16` saying otherwise is
  stale.
- `FnCompiler` (`body/mod.rs:62-108`): nine fields (`fn_scope`, `pkg_scope`,
  `types`, `build`, `names`, `emit`, `code`, `env`, `flow`; `captures` and
  `splice` are gone); `compile` sets the substitution into `TyEnv`
  (`body/compile.rs:277-312`) and finishes through `Code::finish` (`:451`).
- Substitution is by name: `resolve_leaf` looks the environment up by name
  id and falls to the declaration's `#<name>` row (`pkg/state/types.rs:685-689`).

### M12 — spans, host thunks, stubs

- `spans` has one writer (`pkg/body/code.rs:244-246`) and one reader, the
  package's own `finish`, which turns each into a line and column
  (`:391-404`). The VM reads only `pos` (`crates/rut-vm/src/engine/trace.rs:96-102`).
  **No reader needs a function's package.**
- A declared host row's thunk is keyed by its registration string and
  referenced across packages through `ExportedFn.fid` → `ForeignFn.func`
  (`host.rs:367-389`, `pkg/bind.rs:1039-1048`). A host-async call synthesizes
  its four `__start`/`__yield`/`__take`/`__cancel` host family thunks and
  emits `Call` + `HostFuture` at the call site (`asyncfn/host.rs:52-173`,
  `call/foreign.rs:36-70`); an ordinary async call emits `MakeFuture` over
  the callee's own body fid and there is no start wrapper. Intrinsic stubs
  are engine-only (`body/compile.rs:139-185`).

### M13 — pins that move with any of the directions

`compile_bytes.rs` (nine digests); `emit_instantiation.rs:183,212,262,380,428`
(order); `final_id_falsifiers.rs:125,177,222`;
`crates/rut-compiler/tests/param_trait_impls.rs:215-232`; `std_cdn_laws.rs:275`;
`source_pack.rs:186`; `intent_api.rs:60,113`; `crates/rut-ir/tests/type_sites.rs`;
`crates/rut-compiler/tests/parsed_once.rs:369-408` (per-package `spans.1`).

### M15 — a type row's name and `inst`: who writes them, who reads them

- **After the link**, three rows are found by `name.id` and fifteen sites
  read a label through `Program::type_name` (fourteen messages, the reflect
  door); nothing reads an `inst` (§Ground truth 27).
- **Inside a compile**, `inst` has two writers and eleven readers, and a
  crossable row's label is rendered at seven sites. The table's doors have
  14 callers — `intern_row` at `pkg/state/composing.rs:120`, `:137`,
  `:157`, `:167`, `:180`, `:203`, `:232`, `pkg/body/call/trait_static.rs:408`,
  `pkg/resolve/inst.rs:327`, `:394`, `pkg/declare/collect.rs:487`, `:533`;
  `push_row` at `pkg/state/types.rs:76` and `body/capture.rs:125` (plus
  `TypeComposing::future`'s structural intern at `pkg/state/composing.rs:104-110`).
- **The one row-making site that is no declaration's**: `respell_self`
  (`pkg/body/call/trait_static.rs:338-416`) rewrites a struct's fields
  under `Self := concrete` for a devirtualized call and gives the result
  its source's `name` and `inst` (`:404-408`) — a second row with the
  first one's name and `inst`, told apart only by its `kind`.

---

## Pre-flight audit

1. **A stated law?** K1–K18; every edit below is derived from one. The
   systematic rebuild uses five source tables: the datum inventory (old
   `ModuleExports`/`Types`/`ProgramBuild`/`Program` home → record row,
   Linker mint, `Program::finish`, or deletion), the closed key algebra,
   the stage table, the phase×gate matrix, and the vocabulary glossary.
2. **Symptom-only edits?** None. The typed IR exists because K6 and K7
   demand it; lowering because K8; `place`/`place_iface`/`member` and the
   read doors because K9; the compiled data and export surface because
   K10/K17/amendment decision 10/default decisions 21 and 22; the reference closure and import stage because
   K12/default decision 23; owner-labelled diagnostics because default decision 24; the
   module tree's re-keying because K11; the label law because K18.
3. **What dies?** K17, beside what replaces it (including `GraphWalk`,
   `FnKey`/`Inst`/`SigKey`/`TemplateDecl`/`InPkg`, `FnKey::HostThunk`,
   `FnKey::HostThunk(Name)`, `Build::place` as a body
   sink, `ModuleExports`, `TypeEntry.row` in the prose, and the dead names
   Phase 7 must not rename).
4. **Fresh restart?** Written from the contract-first model for "packages
   compile alone": typecheck once to typed IR, lower where types are
   concrete, keys for identity, local tables, one Linker, complete record.
5. **Kept for compatibility?** Nothing. `ModuleExports` and every `Exported*`
   row die with their last readers; no mirrored op enum (default decision 14); no
   separate "lay from the owner's template" path beside `place`; no
   string-keyed host thunks or registration-string keys; no row carries a
   name or `inst` its key already spells (K18); old `Own`/`Host`/`Instantiation`/
   `LocalFn` words are replaced, not aliased. The parked side branch
   `keyed-package-law-host-key` is not merged as-is: its host-key principle
   is re-derived into `NodeKey`/`HostFamily`/`EngineNative` here.
6. **Facts cited?** §Ground truth and §Measured facts, read this session
   and re-read on the landed tree (`31583f0e`); counts updated (site grep
   93/74/19, builder test 12, `emit(` 257/42, line corrections). New ground
   truth entries 28–32 cover export surfaces, dispatch/host/ifaces, the
   reference closure and import stage, and owner-labelled diagnostics.
7. **Current situation with folded code?** §Current situation 1–7 and
   §Measured facts M1–M15 with their sites; Phase 7's old law and shape.
8. **Expected behaviour and the walkthrough?** §Expected behaviour, from the
   `greet`/`app` source to the finished program, in the landed grammar,
   plus the five open-case user examples (parked-stack async body/host
   family; generic struct/method crossing; transitive re-export;
   host/intrinsic/launcher keys; interface object/alias and the structural
   `?T` key).
9. **Disjoint parallel tasks?** Each phase has one coherent task deliverable;
   Phase 7 is one task deliverable with ordered substeps 7a (compiler/tree/
   loader), 7b (editor), 7c (docs/AGENTS); the phase lands as one gate boundary. No parallel task consumes a
   sibling's mid-flight output; where two changes are sequential (Phase 2's
   lowering and its shadow) they are one task deliverable.
10. **Every phase green?** §Gates per phase, and every gate file tripped by
    a phase is in that phase's scope and gate-edit list: `capsule_gate`/
    `public_face`/`stage_tree_gate`/`capsule_gate` in Phases 1–3, 5, 6 and 7
    (Phase 5 in both its parts);
    `body_home_gate`/`pkg_pipeline_gate` where their inventories move;
    `STATE_FILES` for `pkg/state/keys.rs` in Phase 1; `templates.rs` and
    `generic_check.rs` in Phase 5 Part B. Phase 4's judge includes
    `rut-driver`, the examples and `rut-vm` suites in §Gates.
11. **A stranger could implement it?** The contracts define every named
    type/function; the stage table is copied once; the key invariants,
    placeholder/dedup/ordering rules, diagnostic provenance, and the
    per-phase recipes and judges are explicit; `keyed_law.rs` checks the
    contract closure, exhaustive matches, local-id indexes, the
    canonical-by-construction rule and boot keys.
12. **Out of scope explicit?** Yes, including human acts, the embedder's
    registration spelling, the optimizer, tree shaking, and the remaining
    senses of *record*.
13. **Contract closure and mechanical checks?** Every type/function in
    §Contracts is defined there or is a named existing type; no duplicate
    definitions; `Types::place` matches every `TypeKey` variant; every
    contract snippet compiles in its phase's crate (no `self` in a free
    function, no `Option` `.relay`, matching `map_type_ids`/`map_refs`
    signatures, derives on `NodeId`). The pre-flight script checks the
    backticked contract names, the phase scopes against the gate files,
    and that no `once Phase` conditional or `TODO` remains.
14. **Vocabulary?** One concept one word (K15): compiled data not record;
    snapshot is the function; label law with `LabelNames`; `NodeKey`;
    `CaptureCell`/`Derived`; `Future`; `HostFamily`; `Template`/typed IR;
    `LocalBody`; `place` vs `define_body`; `Build::define_body`; one
    spelling of `module_path`; `DepMod.file`/`Stamp.module`/`Stamp::key_of`/
    prelude `mod_path`/`add_row(file)` renamed in Phase 7; deleted words have
    no aliases and no retired-word registry (both registries are deleted).
