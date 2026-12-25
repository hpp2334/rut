# The keyed-package law — a package compiles alone into keyed data (local ids over keys), generics cross as typed IR, and the Linker alone mints program ids

A proposal on `main` at `2e2a7317` — the commit that landed the
file-is-the-module law. Every citation in this plan is on that tree: the
facts were first read at `0ab879b3`, the commit before the landing, through
seven read-only survey passes, and every `path:line` and count was re-read
on the landed tree after the rebase. The landing renamed the import
vocabulary (`use` → `import`, `graph/uses.rs` → `graph/imports.rs`,
`PackageTable::resolve_use` → `resolve_dep`); the plan spells it as landed.
Nothing was committed for this plan beyond this file.

**Locked decisions** (the author's, answered this session):

| question | decision |
|---|---|
| where a dependency's generic body compiles | in **every consumer that meets it**; the consumer records it under `instantiations`; the Linker keeps one body per key |
| how the consumer gets the body | the owner's data carries the generic as **typed IR**; the link phase reads **no source and no AST** |
| where code shape is decided | **S — in the compile.** Concrete bodies are lowered inside their package's compile and stored as code over the package's own tables; a consumer lowers its specialization the same way; the Linker only renumbers |
| ids inside `PkgCompiledData` | **local ids**, each referencing a **key stored once** in a table |
| the module in a `DeclKey` | **`ModuleId`**, the owner's row index — kept for performance: a key carries a `u32` there, not a module path; the module path is stored once, in the owner's `modules` row |
| a module's identity | its **file**: `ModuleTree`'s rows are keyed by the **module path** — the file's path under `src/` — and `add_row` records the doubled spelling (`x.rut` beside `x/index.rut`); the stem is a name derived when source spells it (Phase 8) |
| the file's name | **`module_path`**, everywhere the datum is carried — `ModuleSource`, `ModuleTree`'s row, `ModuleRow`, the editor's `Stamp`; *record* names no file, and the stem is a *name* that rides no "path" word (Phase 8) |
| file import cycles | **rejected** — the landed law already refuses them (G7); this plan leaves that as it landed |
| what "serializable" means | **self-contained data**; interned names may stay session-global `IdentId`s |
| PkgGraph edges | **manifest-driven**: every `deps` row is an edge, every declared dependency is a node |
| what a laid type row stores | its **key and its kind**; a row's name and its `inst` are derived from the key, never carried (K18) |
| a row's provenance | **the key**: `RutType.inst` dies, every reader asks `Types::key_of`, the site that makes a row names its key at `intern_row(row, key)` / `push_row(row, key)`, and reuse is by key — confirmed by the author (K18) |
| `respell_self`'s struct row | an **`Own` row** carrying its source's label — a view a compile derives, no declaration's; confirmed by the author (K18) |

**This plan removes itself.** The author's order: after its last phase, the
plan file is deleted (see "The closing act" at the end of the last phase).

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
  (`graph/emit.rs:141-154`, `:272-402`);
- so two compiles are alive at once, which is why the interner is a
  parameter of every door that interns (`pkg/state/mod.rs:214-220`), why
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

**The order.** The author has ordered the three-phase shape:

1. from the manifests, the PkgGraph; each package compiles **alone**, in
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

**The new law in one line.** *A package compiles alone into keyed data —
local ids over keys — and the Linker alone mints program ids.*

---

## Current situation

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
`pkg/build.rs:194-315`).

### 2. The ask: a consumer re-enters its dependency

```rust
// graph/emit.rs:148-153
let Some((idx, mut node)) = self.graph.take_compiled(&inst.owner) else { return Err(()) };
let result = self.compile_body(names, types, build, inst, &mut node);
self.graph.put_compiled(idx, node);
result
```

`compile_body_inner` then builds the emission's own handle over the
**consumer's** sink (`Build::over(node.pkg, build.lend_program())`,
`graph/emit.rs:285`), runs the dependency's body in the dependency's parked
scope (`bodies::run(scope, names, self, types, &mut eb, roots)`, `:383`),
and appends the diagnostics to the **Emitter's** list (`:384-388`).

The sites that ask:

| ask | sites |
|---|---|
| a body | `pkg/body/call/foreign_generic.rs:205`, `call/foreign_struct.rs:373`, `call/trait_static.rs:452-453` and `:504`, `pkg/body/member.rs:78-81` (which turns `Err` into `u32::MAX` and records nothing), `pkg/mono.rs:259` |
| a type row | `pkg/resolve/inst.rs:216`, `:264`, `pkg/resolve/ty.rs:217`, through `TyEmitter::ask_ty` (`pkg/state/mod.rs:151-161`) |

`Emitter` is threaded as `emit: &mut Emitter` through every stage — the
survey counts 10 `use crate::graph::Emitter;` lines under `pkg/`, 26
`emit:` parameters outside `pkg/body/`, 24 inside it, and 28 `dyn TyEmitter`
parameters. `FnCompiler`'s sixth field is `emit` (pinned:
`capsule_gate.rs:303-316`).

### 3. Keys already exist — as AST handles over program ids

```rust
// filed.rs:52-58
pub(crate) struct InPkg<T> { pub(crate) pkg: Spec, pub(crate) at: InFile<T> }
// pkg/state/mono.rs:63-67
pub(crate) struct InstKey { pub(crate) decl: InPkg<AnyHandle>, pub(crate) args: Vec<TypeId>, pub(crate) origins: Vec<TypeId> }
```

`Types` keys its caches the same way — `type_inst: HashMap<(InPkg<AnyHandle>,
Vec<TypeId>), TypeId>` and `param_rows: HashMap<(InPkg<AnyHandle>, IdentId), TypeId>`
(`pkg/state/mod.rs:102-108`). So the **declaration** half of every key is
already program-wide and data-shaped; the **argument** half is a list of
program `TypeId`s, which is what cannot leave the walk.

### 4. What a package publishes today

`ModuleExports` (`crates/rut-ir/src/program/exports.rs:223-245`, *survey*)
has seven vectors, and every row but the landed `ExportedNamespace`
carries **program** ids: `ExportedFn { fid:
u32, params: Vec<TypeId>, ret: TypeId, .. }`, `ExportedType { ty: TypeId,
impls: Vec<TypeId>, .. }`, `ExportedIface { iface_id: u32, args }`,
`ExportedMethod { fid, params, ret }`. **No code outside `rut-compiler` and
`rut-ir` reads `ModuleExports` or any `Exported*` row** (*survey*).

### 5. What the program carries

| id kind | carried by | walked by `unsettled_id`? |
|---|---|---|
| `TypeId` | 13 `Op` carriers (`Op::map_type_ids`, `program/walk.rs:121-195`), type rows, descriptors, async rows, `ConstVal::TypeId`, `FuncCode.{params,ret,regs}` | yes |
| fid | `Op::Call.func`, `Op::MakeClosure.func`, `vtables[*][*]`, `disposal_impls[*]`, `offers.1` | **no** |
| const index | `Op::Const.k` | **no** |
| iface id | `TyKind::IfaceObj.iface_id` (`types/kind.rs:90-96`), `type_impls.1`, `iface_slots.0` | **no** |
| slot | `Op::CallI.slot` (`ops/op.rs:289-298`), `yield_slot` | **no** |

(*survey*; `program/walk.rs:277-347` visits `TypeId`s only — no
`for_each_fid` exists in `rut-ir`.) The table's fixed prefix — its *boot* rows — is: `BOOT_LEN = 30`
(`types/table.rs:7`), `TypeTable::boot()` is the one constructor
(`types/boot.rs:51-58`), and `Types::new()` starts from it
(`pkg/state/mod.rs:223`). `FuncCode.spans` carries a **package-local**
`ModuleId` with no package key on `Program` (`program/code.rs:49-51`;
written at `pkg/body/code.rs:243-246`).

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

How many op choices read a type (on `2e2a7317`, under `pkg/`):
`repr_of(` 34, `is_ref(` 15, `arith(` 14, `cmpop(` 8, `bitop(` 5,
`elem_of(` 5, `wrap_arith(` 2, `law_of(` 2, `eq_law_of(` 2; `TyKind::`
appears on 150 lines under `pkg/body` (IfaceObj 26, Struct 23, Prim 20,
AsyncFrame 16, Opt 14, Enum 14, Array 11, Map 8, Fn 8). Not every one is an
emission site; §Measured M1 separates them into the twenty decisions a
lowering pass makes.

### 7. Data flow — today

```text
use/import sites → ProgramGraph::collect (Head verdicts) → gate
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
| **typed IR** | a tree: every node typed, every reference a key, **no op** | the typecheck half of the body compiler | the lowering pass |
| **code over local tables** | an ordinary `FuncCode` whose `TypeId`s index the package's own type table and whose fids index the package's own body table | the lowering pass, inside a compile | the package's own data; then the Linker |
| **the `Program`** | the VM's IR: every id a program id | the Linker | the VM |

A concrete body never needs the typed IR to outlive its compile: it is
typechecked, lowered at once, and stored as code. Only a template keeps the
typed IR, because its shape cannot be decided until the arguments are known.

### The two phases

```text
Compiler::compile(root):
  graph = PkgGraph::of_manifests(root)          every deps row an edge; a cycle is a diagnostic
  gate(graph)                                   every parse panel + every unresolved import, at once
  for node in graph, topological order:         dependencies first
      data = pkg::compile(node.pkg, inputs = the node's dependencies' data, borrowed, names)
      the node becomes Compiled(data)
  Program = Linker::link(graph, root)           the ONLY place a program id is minted
```

There is no session-wide object beside the graph: a compile's only view of
another package is the `CompileInputs` the graph hands it, and the Linker
reads the graph.

`pkg::compile` is a function: source in, the dependencies' data in, one
`PkgCompiledData` out. It borrows no other package's scope, AST, table or
sink, and no second compile is ever alive.

### Keys — a package's program-wide identity

```rust
pub(crate) struct DeclKey { pub pkg: Spec, pub module: ModuleId, pub decl: DeclId }
pub(crate) struct DeclId { pub kind: NodeKindId, pub idx: u32 }
// a source node's address in its module's tree — the pair `AnyHandle` is. One arena per
// kind, so an index alone names nothing: a function and a struct can both sit at slot 0

pub(crate) enum TypeKey {
    Fixed(TypeId),                                   // a row of the fixed prefix — the same id in every table and in the program
    Decl { decl: DeclKey, type_args: Vec<TypeKey> },  // a declared struct/enum, instantiated
    Array(Box<TypeKey>), Opt(Box<TypeKey>), Map(Box<TypeKey>, Box<TypeKey>),
    Tuple(Vec<TypeKey>), Fn { params: Vec<TypeKey>, ret: Box<TypeKey> },
    GenericParam { decl: DeclKey, param: IdentId },  // a generic parameter's own row — inside its declaration only
    Own { pkg: Spec, index: u32 },                    // a row a package pushes for itself alone
    Engine { name: Box<str>, type_args: Vec<TypeKey> },  // an engine row — the same row wherever it is made
}
pub(crate) struct IfaceKey { pub decl: DeclKey, pub type_args: Vec<TypeKey> }
pub(crate) enum BodyKey {
    Decl { decl: DeclKey, type_args: Vec<TypeKey> },  // a body that is a source node's
    AsyncStartWrapper(DeclKey),                       // the start wrapper of an exported `async function`
    Host(Box<str>),                                   // a body that is no node's, by a string unique program-wide
}
```

**`type_args` — the type arguments, as keys.** A declared type's or an
interface's are its own, in the order of its generic parameters. A body's
are the substitution it is compiled under, in the order of the generic
that owns it: a generic function's or method's own arguments; the
enclosing generic's, for a lambda or an `async { }` block inside a
generic body (`body/closure.rs:115-145`, `asyncfn/block.rs:167-174`);
empty otherwise. Today's body index derives its list the same way
(`pkg/mono.rs:50-58`). Two consumers that specialize one template write
the same list — which is what makes their two bodies one key.

**`Decl` names four kinds of node:** a function, a method, a lambda and
an `async { }` block — the four `FnKey` variants that are a node under
its package (`pkg/state/mono.rs:9-22`). A lambda and a block have no
generics of their own; inside a generic body each is one body per
enclosing substitution (§Measured M11), which is why they take
`type_args` too.

**`AsyncStartWrapper`** is the wrapper an exported `async function`
crosses through: the plain function that mints the frame and returns the
`Future`, which an importer's call resolves to (`asyncfn/start.rs:6-29`).
The export lane is its only caller (`pkg/exports.rs:255`) and lays one
per export. It takes no `type_args`: a generic `async function` is
refused at its declaration (`pkg/declare/collect.rs:259-264`).

**`Host`** is a body that is no node's — today's `FnKey::HostThunk`
(`pkg/state/mono.rs:23-27`). Four things ride it: a declared host row's
thunk; an engine native's thunk (`body/intrinsic/api.rs:144`); an engine
yield pair's two bodies, the bodyless thunk and its sealing wrapper,
which has code (`asyncfn/engine.rs:91-175`, `:191-280`); a host-async
family's rows (`asyncfn/host.rs:149-240`).

**`Own` and `Engine` — the two kinds of pushed row.** A row a package
pushes for itself is `Own`: a body's per-site row (a frame, a checkpoint
enum, a capture cell — `asyncfn/mint.rs:399`, `:434`,
`body/capture.rs:125`) and the rows a call to an imported async function
mints (`asyncfn/start.rs:149-171`, `:229`, `asyncfn/host.rs:127`,
`:357`). A row whose identity is a name and type arguments is `Engine`,
keyed by the label the mint passes and its answer types' keys — never by
its rendered text, which spells the types' names. Two mints make those:
the engine futures (sleep, select, select-all, completer) and the
`Future<T>` frame view (`pkg/resolve/ty.rs:167-195`).

**An engine mint's rows fold with its bodies.** The mints are memoized
in a registry on `Types` (`asyncfn/mint.rs:276-312`). Today that is the
walk's one table, so the first package to await `sleep` mints one frame
row and one yield pair for the whole program, and the sleep wrapper's
code names that frame row (`asyncfn/engine.rs:136-175`). Under K1 every
package that awaits `sleep` mints its own. The wrapper folds back to one
(`Host`, by label); the frame row folds only because its key is the engine's.
Keyed `Own`, each further package would add a frame row and a
checkpoint enum that the kept wrapper never names.

**The fixed prefix.** Every type table starts with thirty rows that its
one constructor pre-seeds at ids 0..29 — the code's *boot* rows:
`TypeTable::boot()`, `crates/rut-ir/src/types/boot.rs:51-58`, `BOOT_LEN` at
`types/table.rs:7`. They are `nil`, the ten numeric primitives and `bool`,
`str`, `opaque`, `bytes`, the error row, and the optionals of the crossing
primitives (`?str`, `?bytes`, `?opaque`, `?u8` … `?bool`). They belong to
no package and to no declaration, so they have no `DeclKey`. Their key is
`TypeKey::Fixed(id)`: the id itself, the same in every package's table and
in the program, because the VM compares program type ids with these
constants (K14, §Measured M7). The key is named for that property; renaming
the constructor is not in this plan.

**One body per declaration.** A non-generic function has exactly one body,
whether it is private or exported, and an interface-typed parameter does
not change that. Its calls through such a parameter are indirect, and
**the call site is the specialization site**: when a call passes a single
concrete type, the callee may be inlined there and the inlined calls bind
directly (K16). Today is different. A function with an interface-typed
parameter is compiled again per call site that passes a concrete type —
one body per list of "origins", each binding its interface calls directly
(`Inst.iface_origins`, `pkg/state/mono.rs:30-42`) — and a private one is
skipped as a root so that it is not compiled twice
(`pkg/roots.rs:120-146`). This plan drops the variants (Phase 5), so
`BodyKey` has no origins. For compilation an interface-typed parameter does
act as a type parameter — the code's words: "a trait parameter IS an
implicit generic bound" — and its concrete types would have been a second
`type_args`; the plan keeps neither that list nor the bodies it keyed.

`DeclKey` is the triple `InPkg<T>` carries today (`filed.rs:52-58`);
`BodyKey::Decl` is `InstKey` (`pkg/state/mono.rs:63-67`) with keys for ids.
A type's key is its declaration plus its `type_args`; a shape's key is
the shape.

### Local ids — the data's only references

A package's data stores each key it mentions **once** and references it by
its **local id**, the key's index in the package's table:

```rust
pub(crate) struct LocalDecl(pub u32);   pub(crate) struct LocalTy(pub u32);
pub(crate) struct LocalFn(pub u32);     pub(crate) struct LocalIface(pub u32);
```

Inside a package every comparison is a `u32` compare. No local id is ever
compared with another package's; identity across packages is decided by
key, once per table entry, in the Linker.

### The type row — a key and a kind

A laid type row is two things and no more: **what the type is** (its `kind`)
and **who it is** (its key). Everything else today's row carries is one of
those two, spelled again. Take `Pair<i64, str>`:

```rust
// pkg/resolve/inst.rs:393-401 — the row today
RutType {
    name: Name { id: #Pair, text: "Pair<i64, str>" },                   // the declaration and the arguments, rendered
    inst: Some(Inst { base: <Pair's template row>, args: [i64, str] }), // the declaration and the arguments, as ids
    kind: TyKind::Struct { fields: [fst: i64, snd: str] },              // the layout
}
```

The data keeps the last line and the key says the first two —
`TypeKey::Decl { decl: Pair, type_args: [Fixed(8), Fixed(12)] }` is "the
generic named `Pair`, applied to `i64` and `str`", which is all a reader
needs to derive both the label and `inst`:

```rust
/// a laid type row (K18); the kind's ids are this package's
pub(crate) struct TypeEntry { pub key: TypeKey, pub kind: TyKind, pub label: Option<Name> }
```

**The label law — one function, `TypeKey::label`.** A row's name is
derived, never carried, except on the rows a package pushes:

| key | `name.id` | `name.text` |
|---|---|---|
| `Fixed(id)` | the boot row's | the boot row's |
| `Decl { decl, type_args }` | the declaration's (`DeclEntry.name.id`) | the declaration's name, then `<a, b>` when `type_args` is not empty |
| a shape (`Array`, `Opt`, `Map`, `Tuple`, `Fn`) | the family's well-known symbol | today's spelling over the children's labels — `Array<{}>`, `?{}`, `map<{}, {}>`, `({})`, `function(..) -> ..` |
| a pushed row (`Own`, `Engine`) | the row's carried `label` | the row's carried `label` |

A pushed row is the exception because its key spells no `IdentId`: a frame
is keyed `Own { pkg, index }` and labelled `#frame@ping`, a capture cell
`#cell@x@0` (`body/capture.rs:119-122`). Every other reader of a name calls
the one function: the Linker, for each program row it lays, and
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
| `pkg/state/types.rs:1679-1682` — `Future<T>`'s `T` | the key's `type_args[0]` |
| `pkg/resolve/inst.rs:654-680` — substitute a row's arguments | substitute the key |
| `pkg/body/call/trait_static.rs:390-398` — `respell_self` copies name and `inst` | the respelled row is a pushed row (below) |
| `crates/rut-ir/src/program/walk.rs:104-109` — the id walk visits `inst` | the arm is deleted |
| `crates/rut-ir/src/types/table.rs:103-110` — `intern` scans `(name.id, inst, kind)` | reuse is `Keys.by_key` |
| the writers, `pkg/resolve/inst.rs:327-333` and `:394-401` | name the key at the door |

No reader after the link exists: the VM reads no `inst`, and
`Program::finish` reads neither a name nor an `inst`.

**The site that makes a row names its key.** Without `inst` a row cannot
say which instantiation it is, so the two doors where a row enters take it:
`Types::intern_row(row, key)` and `Types::push_row(row, key)` (23 callers,
§Measured M15); `row_mut` patches a kind and changes no key. Reuse is by
key, which is also what keeps two instantiations apart when a parameter
their fields do not mention differs — `Phantom<i64>` and `Phantom<str>` —
where `(name.id, kind)` could not.

`respell_self` (`pkg/body/call/trait_static.rs:329-398`) is the one
row-making site that is no declaration's: for a devirtualized call (D10) it
rewrites a struct's fields under `Self := concrete` and today hands the
result its source's `name` and `inst` — a second row with the first one's
name and `inst`, told apart only by its `kind`. It is what `Own` names, a
row a package pushes for itself: keyed `Own { pkg, index }`, labelled with
its source's name, and memoized on `(key_of(source), key_of(concrete))`,
the class today's scan dedups on.

### The record

```rust
pub(crate) struct PkgCompiledData {
    pub spec: Spec,
    pub modules: Vec<ModuleRow>,              // ModuleId -> { module_path: the file's path under src/, the row's identity }
    pub decls: Vec<DeclEntry>,                // LocalDecl -> a declaration, public or private, and its key
    pub types: Vec<TypeEntry>,                // LocalTy  -> { key, kind } — what the type IS; who it is, is the key
    pub ifaces: Vec<IfaceEntry>,              // LocalIface -> { key, descriptor }
    pub bodies: Vec<BodyEntry>,               // LocalFn  -> code over local ids, or a reference to code elsewhere
    pub instantiations: Vec<Instantiation>,   // what this package specialized from a template
    pub templates: Vec<Template>,             // the generics this package EXPORTS — typed IR
    pub consts: Vec<ConstVal>,
    pub offers: Vec<(Name, LocalFn)>,
    pub type_impls: Vec<(LocalTy, LocalIface)>,
    pub dispatch: DispatchRows,               // vtable rows, disposal, yield slots, async rows
    pub host_rows: Vec<HostRowRecord>,
}

/// a laid type row (K18); the kind's ids are this package's, and `label` is Some on a pushed row only
pub(crate) struct TypeEntry { pub key: TypeKey, pub kind: TyKind, pub label: Option<Name> }
pub(crate) enum BodyEntry { Defined(FuncCode), Foreign(BodyKey) }    // FuncCode's ids are this package's

/// the author's shape: a generic's key and its arguments' keys, each referenced by local id
pub(crate) struct Instantiation { pub generic: LocalDecl, pub arguments: Vec<LocalTy>, pub body: LocalFn }

pub(crate) struct Template {
    pub decl: LocalDecl,                      // the generic this is the body of
    pub params: Vec<IdentId>,                 // in order
    pub ir: TypedIr,                          // typed IR over the parameters
}
```

- **A type's kind is stored as the package laid it.** A dependency's kind is
  never re-derived by the Linker: the first package that shows a key
  supplies the program's row, built from that kind and the key (K18,
  §The type row). A declared type's structure lives with the declaration
  that owns it, and `place` (below) is how another package obtains a row
  from it.
- **A `Foreign` entry is a reference, not a copy.** `app` calling `len` records one
  line: "the body with this key". `len` is compiled exactly once, in
  `greet`.
- **A template is typed IR.** It carries no ops, so nothing in it was
  decided for a particular `T`.
- **A module row is the module's file.** `ModuleRow { module_path }` is the
  module's **module path** — its file's path under `src/` (`index.rut`,
  `a/b.rut`, `a/b/index.rut`), the row's identity (K11), the root at row 0 —
  the row `DeclKey.module` indexes. A consumer reads it for one diagnostic,
  the S9 refusal's `{file}` (`DepMod.file`, `pkg/scope/foreigns.rs:513`).
  The stem of that path is the module's NAME, never its identity:
  `ModuleEdges::name_of` derives it when source spells one — a diagnostic's
  file label, a host row's registration string, a capability key — and no
  row is looked up through it (K11, Phase 8). The Linker compares
  `DeclKey.module` as an index and asks no name, and so does a consumer: the
  import index hands a dependency module as the owner's `ModuleId`, resolved
  once in the graph (Phase 6, Task A.3), so no reader of the data turns a
  module path into a row.

### The typed IR

The body compiler's walk is fused typecheck + emit (`pkg/body/mod.rs:1-6`).
It is split in two halves that share one intermediate:

```text
typecheck half (the walk, emission removed) ──▶ typed IR ──▶ lowering half ──▶ code over local tables
```

**Rules of the typed IR:**

- **T1 — typed, keyed, op-free.** Every node carries its type as a key
  expression and every reference as a key. No node holds an `Op`, a
  register or a label.
- **T2 — keyed from birth.** A node's type is recorded as a key the moment
  inference fixes it (through `Keys`, below). The same text serves an own
  body, a template and a specialization.
- **T3 — open exactly where `T` matters.** The typed IR records everything
  typecheck resolved and leaves open the twenty decisions of §Measured M1
  — no more.
- **T4 — one reader makes code of it.** Lowering is a function of (typed
  IR, the type table in hand, the members by key) and writes into the code
  sink in hand. It never reads an AST node.

**The inventory** — one node per form the walk dispatches on (the 25
`ExprRef` and 11 `StmtRef` variants, §Measured M14):

| form | the node carries | decided at lowering |
|---|---|---|
| `Lit` | the literal's value and suffix; the type when the context fixes it | K6 the register type and bits |
| `Path` | which kind: a local binding, a module const (its key and value), an enum member (the enum's key, the index), a function (its body key) | D7 a `ConstVal::TypeId`; D8 a fn value's closure |
| `Call`, `Method` | the receiver, the member name, the arguments, the receiver's type; what typecheck could resolve — a free fn's key, a concrete member's key, an intrinsic id, an interface and method under a bound — or **open** when the receiver's type mentions a parameter | D8 the target, D9 the dispatch form, D10 devirtualization, D16 inlining, D5 an intrinsic expansion |
| `Field` | the receiver, the name; the index when the receiver's type is concrete | D2 the repr; the index when open |
| `Index` | the receiver, the index | D9 the family, D3 |
| `Unary`, `Binary` | the operator, the operands, their types and the result type | D5 the family, D4 the `==` law, D11 |
| `Assign` | the place (a binding, a field chain, an index, a map entry), the value, the compound operator | D1, D2, D3, D5, D11 |
| `Cast` | the operand, both types | D5 `Conv` |
| `Tuple`, `Record`, `ArrayLit`, `ArrayRepeat`, map literal | the elements; the result type | D7 the `ty` operand |
| `FStr` | the parts | D11 |
| `Lambda` | its own typed IR, its parameter types, **the captured and the assigned sets** | D13 promotion, D8 its body key, D7 the cells |
| `Block`, `If`, `WhenExpr` | the statements, the arms, the result type | D14 the merge move, D12 a fold |
| `When` | the scrutinee, the arms, the patterns | D4, D12 |
| `Await`, `AsyncBlock` | the operand; the block's typed IR and captured locals | D18 the frame |
| `Typeid` | the type | D7 `ConstVal::TypeId` |
| `Let`, `Return`, `Break`, `Continue`, `Expr` | the binding and its type; the value | D1, D13 |
| `While`, `ForOf`, `ForC` | the parts; the loop binding | D15 the loop family, D13 |
| `Self`, `Assert`, `Error` | — | the self binding; never lowered; never lowered |

### Lowering — the pass that decides code shape

Lowering makes the twenty decisions (§Measured M1, D1–D20) for one body
with concrete types. It is the emission half of today's walk, re-homed:
each `lower_*` function owns one inventory row and holds the code that
today sits at the M1 sites. It uses the emitter's existing capsules —
`Code`, `Captures`, `Splice`, `Weave`, and a register-and-cell allocation
for bindings — and ends in today's `Code::finish`, so the optimizer runs
where it runs now.

Lowering has exactly **two callers**, both inside a compile:

1. a package's **own body**, right after its typecheck;
2. a **specialization**, right after substitution.

Never the Linker.

**The one door lowering asks about names.** Deciding a call on a concrete
receiver needs that type's members:

```rust
impl Lowerer<'_> { fn member(&mut self, ty: TypeId, name: IdentId) -> Option<MemberKey> }
```

An own type answers from the scope; a placed type answers from its owner's
`decls` through the row's key. This is the only name question that
survives typecheck, because it is the only one whose answer depends on
`T`.

### Templates — how a generic's body crosses

**A generic is a declaration; a template is compiled data.** The plan keeps
the words apart:

| word | what it is | where it lives |
|---|---|---|
| **generic** | a declaration with type parameters — `first<T>`, `struct Pair<A, B>`, a generic method | the source; `decls`, under a `DeclKey`, with its parameters and bounds |
| **type template** | a generic struct's fields laid over its parameters — field types as key expressions with `GenericParam` leaves (today's "template row", `pkg/declare/collect.rs:629`) | `DeclEntry::Struct { fields }` |
| **template** | the body of an exported generic function or method, typechecked once | `Template { decl, params, ir }`, in `templates` |
| **instantiation** | a concrete type or body made from a template | a type by `place`; a body by substitution and lowering, listed in `instantiations` |
| **to specialize** | to make a body from a template: substitute the parameters, then lower | the consumer's compile |

What has no template: a generic struct (it has a type template), a private
generic (compiled per call site in its own package — decision 8), a
closed-union exported generic (enumerated concretely by its owner —
decision 9), and a declaration without a body. Below, *the template* always
means the third row.

**A template is the generic's body typechecked once, against its own
parameter rows, and recorded as typed IR.**

Typecheck never needs the concrete `T`: a bare `T` has no methods and a
bound is admission-only, so the walk resolves every name and fixes every
type as a key expression with `GenericParam` leaves. Nothing is stubbed, because
nothing is emitted: the stubs today's generic check mints are artifacts of
emitting against placeholders (§Measured M1).

A consumer that meets an instantiation does two things, both in its own
compile:

```rust
// pkg/templates.rs
pub(crate) fn specialize(deps: &[BoundDep<'_>], types: &mut Types, build: &mut Build, names: &mut Interner,
                         tpl: &Template, type_args: &[TypeKey]) -> TcResult<u32> {
    let ir = tpl.ir.substitute(&tpl.params, type_args);   // 1. GenericParam leaves -> the arguments' keys; pure
    lower::body(deps, types, build, names, &ir, &shape(tpl, type_args))   // 2. the same lowering pass
}
```

It reads the template and the declarations the template names. It reads no
source and no AST. The twenty decisions are made here, with `T` known.

### The one crossing door

```rust
impl Types {
    /// make `key` a row of THIS table and answer its local id
    pub(crate) fn place(&mut self, deps: &[BoundDep<'_>], key: &TypeKey) -> TypeId;
}
```

To use a dependency's type a package places its key into its own table: a
`Fixed` key is that very row; any other key is found in the owner's `types`
(as `{ key, kind }`), and that `kind` is re-laid here by placing each
embedded id through its key. The table in hand then receives
`RutType { name: label(key), kind }` — the name derived, as K18 says. The
result is memoized by key, so a type has exactly one local row however many
lanes place it. `place` is the **only** way a fact about another package's
type enters a compile.

`Keys` is the two-way memo behind it, written at the three doors where a
row enters or changes (§Measured M2: `intern_row`, `push_row`, `row_mut`).
The first two take the key from the site that makes the row —
`intern_row(row, key)`, `push_row(row, key)` — and `by_key` is the reuse
test (§The type row):

```rust
pub(crate) struct Keys {
    by_id: HashMap<TypeId, TypeKey>,     // a row this package minted or placed -> its key
    by_key: HashMap<TypeKey, TypeId>,    // the reverse: the placement memo
}
```

### The Linker — the only minter

```rust
impl Linker<'_> { pub(crate) fn link(graph: &ProgramGraph<'_>, root: &Spec) -> Result<Program, Vec<Diag>> }
```

1. **Number types.** Packages in topological order, each table in local
   order. A key seen for the first time takes the next program row, built
   there from the package's stored `kind` (its local ids mapped) and the
   label law (K18); a key seen again maps to the row already taken. Fixed
   rows map to themselves.
2. **Number interfaces** by key; derive the slot table from the final
   descriptors.
3. **Number bodies.** The same walk over `bodies`. A `Defined` body whose
   key is unclaimed takes the next fid; a duplicate or a `Foreign` entry maps to
   the claimed fid. **This is the duplication removal.**
4. **Number consts** by union on value, after their `TypeId`s are
   renumbered.
5. **Renumber** each kept body in place: `params`, `ret`, `regs`, then
   every op's type operands, call targets, slots and const indices.
6. **Assemble** `Program` — the built rows, descriptors, the sorted union of
   `type_impls`, the dispatch rows through the numberings, consts, funcs,
   offers.
7. **Prove, then finish.** Every reference resolves; every declared pair
   fills every slot; `unsettled_ref`; `Program::finish()`.

The program's function order is packages in topological order, each
package's bodies in local order, duplicates skipped. Same source ⇒ the same
`Program`.

### The proof grows to every reference

`Program::unsettled_id` becomes `unsettled_ref`: its walk gains the four
sites it cannot see today — fid, slot, interface id, const index
(§Measured M7). The Linker is the one minter of all five kinds, so one
proof covers all five.

### The graphs

**The module graph is a DAG, and a module is its file (K11).** An import
cycle between files is refused by the landed law: `ModuleEdges::resolve_graph`
reports a back edge as `SpecEdge::Cycle` (`mods/edges.rs:129`) and the
recording door refuses it (G7, `:392`); this plan changes nothing there. The
tree's rows are keyed by the module path (Phase 8):
`ModuleTreeBuilder::add_row` answers a file's `ModuleId` and records the
doubled spelling, and a specifier's stem reaches a row by probing its two
spellings (`ModuleTree::row_of_stem`).

**The PkgGraph is the manifests'.** From the root, every `deps` row (and
the root's `dev-deps`) is an edge to the package that answers that name;
recursion is cycle-guarded; the prelude is every node's virtual dependency.
A dependency nobody imports is still a node: it compiles, its exported
bodies ship, and its diagnostics surface.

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
import { Vec2, first, len } from "greet";

offer function main() {
    let v = Vec2 { x: 3.0, y: 4.0 };
    let n = first([10, 20], -1);
    let d = len(v);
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
| `first<T>` | a template, a specialization, an `instantiations` record |
| `shout` | a private body: compiled, never exported |
| `main` | an `offer function` |

#### Three names for one thing

| identity | what it is | who sees it |
|---|---|---|
| **key** | the thing's program-wide identity | stored once per package; compared only by the Linker |
| **local id** | the key's index in one package's table | the compiler, while compiling that package |
| **program id** | the number the VM sees | minted once, by the Linker |

`Vec2` is one key. It might be local `t30` in `greet`'s table and `t31` in
`app`'s; neither is the program's `TypeId(41)`.

#### Step 1 — the whole compile

```rust
// graph/walk.rs
pub(crate) fn compile_pkgs(table: &PackageTable, root: &Spec, names: &mut Interner) -> GraphOutput {
    let graph = match ProgramGraph::of_manifests(table, root) {
        Ok(g) => g,
        Err(diags) => return GraphOutput { diags, program: None },
    };
    if let Err(diags) = gate(table, &graph) {
        return GraphOutput { diags, program: None };
    }
    for i in 0..graph.node_count() {                         // dependencies first
        let inputs = graph.inputs_of(i);                     // this node's dependencies' data, borrowed
        match pkg::compile(graph.pkg_at(i), inputs, names) {
            Ok(data) => graph.put_compiled(i, data),
            Err(diags) => return GraphOutput { diags, program: None },
        }
    }
    match Linker::link(&graph, root) {
        Ok(program) => GraphOutput { diags: Vec::new(), program: Some(program) },
        Err(diags) => GraphOutput { diags, program: None },
    }
}
```

#### Step 2 — the package graph, from the manifests

```rust
// graph/program.rs
fn collect(&mut self, spec: &Spec) -> Result<usize, Vec<Diag>> {
    if let Some(&i) = self.indices.get(spec) { return Ok(i); }
    let pkg = self.table.resolve(spec)?;
    self.visiting.insert(spec.clone());
    let mut deps = vec![self.prelude()?];                   // builtin: every package's virtual dependency
    for name in pkg.manifest.deps.keys().chain(dev_deps_of_the_root(pkg, self.root)) {
        let dep = self.table.resolve_dep(spec, name, self.root)?;   // not loaded / ambiguous → C2
        if self.visiting.contains(&dep.pkg.spec) {
            return Err(cyclic_import(spec, &dep.pkg.spec));         // C3
        }
        deps.push(self.collect(&dep.pkg.spec)?);
    }
    let i = self.nodes.len();
    self.nodes.push(Node::Collected(CollectedPkg { pkg, deps }));
    self.indices.insert(spec.clone(), i);
    self.visiting.remove(spec);
    Ok(i)
}
```

```text
node 0  builtin   (the prelude)
node 1  greet     deps: builtin
node 2  app       deps: builtin, greet
```

#### Step 3 — the gate

Unchanged from today: every package's parse errors and every unresolved
import head, collected and reported together. Nothing compiles unless the
list is empty.

#### Step 4 — one package's compile

```rust
// pkg/pipeline.rs
pub(crate) fn compile<'g>(pkg: &Pkg, inputs: CompileInputs<'g>, names: &mut Interner)
    -> Result<PkgCompiledData, Vec<Diag>>
{
    let CompileInputs { deps, imports } = inputs;  // the dependencies' data, borrowed; this package's imports
    let mut scope = PkgScope::new(pkg, imports);
    let mut types = Types::new();                  // THIS package's table — minted here, nowhere else
    let mut build = Build::over(pkg);              // THIS package's code

    let diags = match run(names, &deps, &mut scope, &mut types, &mut build) {
        Ok(()) | Err(()) => build.take_diags(),
    };
    if !diags.is_empty() {
        return Err(diags);
    }
    Ok(data::snapshot(pkg, &scope, &types, &build, &deps))
}

fn run(names, deps: &[BoundDep<'_>], scope, types, build) -> TcResult<()> {
    host::lay(scope.pkg(), names, types, build)?;
    let bound = bind::deps(deps, names, scope, types, build)?;
    bind::must_bind(scope, &bound, build)?;

    declare::all(scope.pkg(), names, scope, types, build)?;
    exports::mint_rows(scope, names, deps, types, build);

    bodies::run(scope, names, deps, types, build, roots::published(scope))?;
    mono::drain(scope, names, deps, types, build)?;
    mono::build_vtables(scope, names, deps, types, build)?;
    mono::disposal_impls(scope, types, build);

    bodies::run(scope, names, deps, types, build, roots::private(scope, types)?)?;
    mono::build_vtables(scope, names, deps, types, build)?;

    templates::typecheck(scope, names, types, build)?;          // was generic_check::check
    Ok(())
}
```

The stage order is today's. What is gone is the third parameter on every
line: no stage receives a handle on another package. A body's journey
through this schedule is `drain` → **typecheck** (the walk, recording) →
**lower** (`lower::body`) → `Code::finish` → `place`.

#### Step 5 — `greet` typechecks `first` and records its template

The walk over `first`'s body, with `T` bound to its parameter row, records
this — keyed from birth, no ops:

```text
; greet's template for first<T>
b0  param xs        : Array(GenericParam(first, T))
b1  param fallback  : GenericParam(first, T)

n0  Local(b0)                                   : Array(GenericParam(first, T))
n1  Call { recv: n0, member: len, dispatch: Open }        : i32      ← the receiver mentions T
n2  Lit { value: 0 }                            : i32
n3  Binary { op: Eq, lhs: n1, rhs: n2 }         : bool
n4  Local(b1)                                   : GenericParam(first, T)
n5  Return { value: n4 }
n6  Lit { value: 0 }                            : i32
n7  Index { recv: n0, index: n6 }               : GenericParam(first, T)
n8  Return { value: n7 }
n9  If { cond: n3, then: [n5], else: [n8] }
```

`dispatch: Open` is the whole deferral: whether `len` is a native on an
array, a method on a struct, or a refusal is decided when `T` is known.
`greet`'s ordinary bodies (`len`, `shout`) went straight on to lowering.

```text
greet's data
  decls     d0 Vec2   struct    export    fields x: f64 (public), y: f64 (public)
            d1 len    function  export   (Vec2) -> f64
            d2 first  function  export   generic <T>   ([T], T) -> T
            d3 shout  function  private  (str) -> str
  types     t0 … t29  the fixed prefix
            t30  { key: Decl(greet, m0, d0), kind: Struct { x: f64, y: f64 } }
  bodies    f0  len      Defined   key Body(greet, m0, d1) []
            f1  shout    Defined   key Body(greet, m0, d3) []
  templates first<T>   (the typed IR above)
  instantiations   —
```

`shout` is in `decls` although nobody outside can name it: a template may
call private helpers, so `decls` records everything.

#### Step 6 — `app` compiles alone

1. **Imports.** Each name is looked up in `greet`'s `decls`; `import {
   shout }` would be refused at the line. For `Vec2`, `app` **places** the
   key into its own table:

   ```rust
   // pkg/state/keys.rs
   impl Types {
       pub(crate) fn place(&mut self, deps: &[BoundDep<'_>], key: &TypeKey) -> TypeId {
           if let Some(ty) = self.keys.by_key(key) { return ty; }        // memoized: one local row per key
           let ty = match key {
               TypeKey::Fixed(id) => *id,
               _ => {
                   let owner = deps.owner_of(key);                      // the package whose table holds this key
                   let kind = owner.relay(key, |k| self.place(deps, k)); // its kind, each embedded id placed
                   let row = RutType { name: label(key, deps), kind };  // K18: the name is derived
                   self.intern_row(row, key.clone())                    // the site that makes the row names its key
               }
           };
           self.keys.record(ty, key.clone());
           ty
       }
   }
   ```

2. **`len(v)`.** `len` is `greet`'s body. `app` records a **foreign entry** and
   emits `Op::Call { func: f1 }`, where `f1` is `app`'s local slot for it.
3. **`first([10, 20], -1)`.** The call site infers `T = i32`, finds the
   template, substitutes, and lowers with the same pass `greet` used for
   `len`:

   ```text
   ; app's code for first<i32>      key Body(greet, m0, d2) [Fixed(i32)]
   ; params  r0 : [i32]   r1 : i32        ret: i32
    0 arr.len     r2, r0                    ; D9: an array's len is a native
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
app's data
  modules   m0 = index.rut
  decls     d0 main (own)       d1 Vec2, d2 first, d3 len   (references into greet's data)
  types     t0 … t29 the fixed prefix
            t30 { key: Decl(greet, m0, d0), kind: Struct { x: f64, y: f64 } }  — placed from greet
            t31 { key: Array(Fixed(i32)),     kind: Array { elem: i32 } }       — minted for the call
  bodies    f0  main         Defined   key Body(app, m0, d0) []
            f1  len          Foreign   key Body(greet, m0, d1) []
            f2  first<i32>   Defined   key Body(greet, m0, d2) [Fixed(i32)]
  instantiations   { generic: d2, arguments: [t7], body: f2 }
```

Three kinds of body entry: **`main`** is `app`'s own; **`len`** is a
foreign entry, one line pointing at `greet`'s body; **`first<i32>`** was lowered
here from `greet`'s template and is keyed by **`greet`'s** declaration
plus the arguments — which is what lets the Linker recognize it later.

#### Step 7 — the Linker

```rust
// link/mod.rs
pub(crate) struct Linker<'w> {
    graph: &'w ProgramGraph<'w>,
    types: HashMap<TypeKey, TypeId>,     // key -> program row
    ifaces: HashMap<IfaceKey, u32>,
    bodies: HashMap<BodyKey, u32>,       // key -> program fid
    per_pkg: HashMap<Spec, Numbering>,
}
/// indexed by local id: this package's local id -> the program id
struct Numbering { types: Vec<TypeId>, fns: Vec<u32>, ifaces: Vec<u32>, consts: Vec<u32> }

impl<'w> Linker<'w> {
    pub(crate) fn link(graph: &'w ProgramGraph<'w>, root: &Spec) -> Result<Program, Vec<Diag>> {
        let mut l = Linker { graph, ..Default::default() };
        l.number_types();        // 1
        l.number_ifaces();       // 2
        l.number_bodies()?;      // 3 — the duplication removal
        l.number_consts();       // 4
        let funcs = l.renumber_bodies();
        let mut program = l.assemble(root);
        l.prove(&program)?;      // 7
        program.finish();
        Ok(program)
    }

    fn number_bodies(&mut self) -> Result<(), Vec<Diag>> {
        for (spec, data) in self.graph.compiled() {                 // graph order
            let mut numbering = Numbering::default();
            for (local, entry) in data.bodies.iter().enumerate() {
                let fid = match self.bodies.entry(entry.key()) {
                    Entry::Occupied(claimed) => match entry {  // the same key is already compiled
                        BodyEntry::Foreign(_) => *claimed.get(),
                        BodyEntry::Defined(_) => *claimed.get(),   // a duplicate: its code is dropped
                    },
                    Entry::Vacant(v) => match entry {
                        BodyEntry::Foreign(key) => return Err(nothing_compiled(key)),   // L1
                        BodyEntry::Defined(_) => { let fid = self.next_fid(); v.insert(fid); fid }
                    },
                };
                numbering.fns.push(fid);
            }
            self.per_pkg.insert(spec.clone(), numbering);
        }
        Ok(())
    }
}
```

| package | local id | entry | key | outcome |
|---|---|---|---|---|
| greet | `t30` | `{ key, kind }` | `Decl(greet, d0)` | claims `TypeId(41)`; its kind builds the program row |
| app | `t30` | `{ key, kind }` | `Decl(greet, d0)` | maps to `TypeId(41)` |
| app | `t31` | `{ key, kind }` | `Array(Fixed(i32))` | claims `TypeId(42)` |
| greet | `f0` | Defined | `(greet, d1) []` | claims fid 62 |
| greet | `f1` | Defined | `(greet, d3) []` | claims fid 63 |
| app | `f0` | Defined | `(app, d0) []` | claims fid 64 |
| app | `f1` | Foreign | `(greet, d1) []` | resolves to 62 |
| app | `f2` | Defined | `(greet, d2) [i32]` | claims fid 65 |

Renumbering is in place, per kept body:

```rust
// link/renumber.rs
fn renumber(fc: &mut FuncCode, n: &Numbering) {
    let ty = |t: TypeId| n.types[t.as_bits() as usize];
    fc.params.iter_mut().for_each(|t| *t = ty(*t));
    fc.ret = ty(fc.ret);
    fc.regs.iter_mut().for_each(|t| *t = ty(*t));
    for op in &mut fc.code {
        op.map_type_ids(&ty);                            // the 13 type operands — exists today
        op.map_refs(&|r| match r {                       // fid, slot, const — new, beside it
            Ref::Fn(f) => Ref::Fn(n.fns[f as usize]),
            Ref::Slot { iface, method } => Ref::Slot(self.slot(n.ifaces[iface as usize], method)),
            Ref::Const(k) => Ref::Const(n.consts[k as usize]),
        });
    }
}
```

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
`instantiations`. The Linker sees three bodies with one key, keeps the first
in graph order (`libb`'s), and drops the other two. No package ever knew
about the others.

#### The finished program

```text
fn #0 … #61   builtin's functions
fn #62  greet · len          (Vec2) -> f64
fn #63  greet · shout        (str) -> str
fn #64  app · main           () -> nil
fn #65  app · first<i32>     ([i32], i32) -> i32
```

The VM boots this exactly as it boots a program today.

### Diagnostics

| id | site | text |
|---|---|---|
| C1 | the landed law, untouched | ``cyclic import: `{file}` is already being resolved`` (G7, `mods/edges.rs:392`) |
| C2 | `PkgGraph::of_manifests`, an unresolvable row | `` `{consumer}` declares dependency `{name}` — nothing loaded answers it ``; the existing `ResolveError` rows for an ambiguous name (`session/error.rs:49-115`) |
| C3 | `PkgGraph::of_manifests`, a package cycle | ``cyclic import: `{dep}` is already being compiled`` (today's text, `graph/program.rs:234-242`; now unpositioned) |
| L1 | the Linker, a `Foreign` entry no package has compiled | ``nothing defines `{owner}`'s `{decl}` — its body compiled nowhere`` |
| L2 | the Linker, a declared pair with an unfilled slot | today's text, unchanged (`graph/emit.rs:659-664`) |
| L3 | the Linker, an unsettled reference | today's `{site} carries type id {id}, which names no row` (`graph/emit.rs:677-681`), generalized to every reference kind |

Unchanged: every diagnostic a package's own compile records. A broken
exported generic body is refused **by its owner** when its template is
typechecked, whether or not anything instantiates it; a diagnostic that
depends on `T` is recorded by the compile that lowers the instantiation,
against the owner's span — exactly where it is recorded today.

### Acceptance criteria

1. `rg -n '\b(Emitter|TyEmitter|ask_ty|lend_program|InPkg|InstKey|ModuleExports|ExportedFn|ExportedType|ExportedIface|ExportedInherent|ExportedGenericFn|CompiledPkg|reserve_scratch|mint_member_stub|defer_value|module_ids)\b' crates/*/src`
   is empty; `stage_tree_gate.rs`'s `RETIRED_SPELLINGS` lists every one.
2. `rg -n '\bDoc\b|\bAst\b|PkgFiles|PkgScope' crates/rut-compiler/src/pkg/lower crates/rut-compiler/src/typed crates/rut-compiler/src/keyed crates/rut-compiler/src/link`
   is empty: the typed IR, lowering, the keyed data and the Linker name no
   source and no tree. `crates/rut-compiler/tests/keyed_law.rs` pins it.
3. `rg -n '\bOp::' crates/rut-compiler/src/pkg/body` matches nothing: the
   typecheck half emits nothing.
4. `rg -n 'Types::new\(\)' crates/rut-compiler/src` answers exactly one
   site, inside `pkg/pipeline.rs`.
5. `crates/rut-driver/tests/keyed_link.rs` passes:
   `a_diamond_keeps_one_body_per_key`, `a_foreign_body_resolves_to_its_owner_s`,
   `two_packages_anonymous_families_are_one_program_row`,
   `same_named_declarations_in_two_packages_keep_their_own_bodies` (still `44`),
   `the_program_is_identical_across_runs`, `a_foreign_body_nobody_compiled_is_one_diagnostic`,
   `a_declared_but_unimported_dependency_compiles`,
   `two_packages_awaiting_the_same_engine_future_keep_one_frame_row`.
6. `crates/rut-driver/tests/templates.rs` passes:
   `a_specialized_body_equals_the_directly_compiled_one` (the frozen
   digests over every generic fixture), `a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer`,
   `a_lambda_inside_a_generic_specializes_per_enclosing_substitution`,
   `an_async_block_inside_a_generic_body_specializes_with_the_enclosing_substitution`.
7. The module graph law is untouched: `crates/rut-driver/tests/specifiers.rs`
   passes as landed.
8. Every digest in `crates/rut-driver/tests/compile_bytes.rs` is unchanged
   through Phase 4; from Phase 5 on it is re-pinned only where a phase's
   declared delta moves it, and the delta is written beside it.
9. `crates/rut-driver/tests/one_body.rs` passes:
   `a_private_function_with_an_interface_parameter_compiles_once`,
   `an_inlined_call_site_binds_the_member_directly`,
   `a_dead_private_function_with_an_interface_parameter_is_still_checked`.
10. The gates in §Gates are green at the end of every phase.
11. `rg -n '\brow_of_key\b|ModuleEdges::key_of' crates/*/src` is empty, and
    `.key(` names no module door under `crates/rut-compiler/src` or
    `crates/rut-lsp/src`: a module's name is `name_of` of its module path
    and no row is found through it. Through Phase 8 the nine digests and
    every diagnostic text are unchanged.
12. `crates/rut-compiler/tests/keyed_law.rs` pins K18: `TypeEntry` has exactly
    the fields `key`, `kind`, `label`, and `label` is `Some` only on a pushed
    row; `rg -n 'types::Inst\b|\.inst\b' crates/*/src` is empty; `label`
    spells `Pair<i64, str>` for `Decl { Pair, [i64, str] }` and `Array<i32>`
    for `Array(i32)`.
13. The module path has one spelling (Phase 8): `rg -n '\.record\(|\bmod_path\b|doc_mod_path|own_records|\brecord_of\b' crates/*/src`
    is empty, and so is `rg -n "record's|RECORD|record →|root-relative record" AGENTS.md docs/src/reference/modules-and-visibility.md`
    — *record* names no file.

---

## The law / decision cascade (binding on the implementer)

**K1 — A package compiles alone.** `pkg::compile(pkg, inputs, names) ->
PkgCompiledData` is a function. Its only view of another package is the
`CompileInputs` the graph hands it — its dependencies' data, borrowed. It
borrows no other package's scope, AST, table or sink. One compile is alive
at a time; packages compile in topological order.

**K2 — Keys name; local ids reference.** Every entity a package's data
mentions has a key. The data stores each key once and references it by its
local id. No program id exists before the Linker; no two packages' local
ids are ever compared.

**K3 — A key names a declaration.** `DeclKey { pkg, module, decl }` is the
one program-wide identity of a declaration — the triple `InPkg<T>` carries
today. `InPkg<T>` dies; `InFile<T>` stays. The module is a `ModuleId`, the
owner's row index, not its path — for performance: a key carries a `u32`
there and compares as an integer, and the path is stored once, in the
owner's `modules` row. A dependency's `ModuleId` means nothing outside that
dependency's rows: every reference takes it from the dependency's own tree
or data and never computes it (the author's decision).

**K4 — The Linker alone mints ids.** It numbers keys once and renumbers
every reference through its package's numbering. Nothing after it
renumbers, and nothing before it mints a program id.

**K5 — One body per key ships.** Duplicates are removed by key; the copy
kept is the one compiled by the earliest node in topological order.

**K6 — An exported generic's body crosses as a template.** A *generic* is
a declaration; a *template* is the typed IR its owner records from that
declaration's body, typechecked once. A consumer that meets an instantiation
**substitutes** the template and **lowers** it in its own compile, then
records it under `instantiations`.

**K7 — The typed IR is typed, keyed and op-free, and open exactly where
`T` matters.** Rules T1–T4 (§Expected behaviour). Its node set is the
inventory table: one node per form the walk dispatches on.

**K8 — Lowering decides code shape, and it decides in a compile.** The
twenty decisions of §Measured M1 are made by the lowering pass and nowhere
else. It has two callers — a package's own body, a specialization — and
never the Linker.

**K9 — Two crossing doors, no more.** A fact about another package's type
enters a compile only through `Types::place`; a fact about a concrete
type's members only through the lowering's `member` door. There is no
carried row, no re-spelled id, no second table of a dependency's types.

**K10 — The link reads data only.** `link/` and `keyed/` name no `Doc`,
`Ast`, `Pkg`, `PkgFiles` or `PkgScope`. Names in data stay session-global
`IdentId`s with their `Name.text` sidecars.

**K11 — The module graph is a DAG, and a module is its file.** An import
cycle between files is refused by the landed law (G7); this plan leaves that
as it landed. The graph is verified, not ordered. `ModuleTree`'s rows are
keyed by the module path — the file's path under `src/` (`index.rut`,
`a/b.rut`, `a/b/index.rut`) — and keep today's order: the root first, then
by the module's name, so no `ModuleId` moves.
The stem is the module's NAME: `ModuleEdges::name_of` derives it when
source spells one (a diagnostic's file label or text, a host row's
registration string, a capability key), and it is never a row's identity — no
row is looked up through it. A specifier's stem reaches a row by probing its
two spellings (`ModuleTree::row_of_stem`). The two spellings of one name are
refused twice: at the specifier (the landed law) and by `add_row`, which
records the doubled spelling (`ModuleTree::doubled`) — an empty list after
the compiler's load, a reported list in the editor (Phase 8).

**K12 — The PkgGraph is the manifests'.** Every `deps` row (and the root's
`dev-deps`) is an edge. Compilation is no longer import-driven.

**K13 — The proof covers every reference.** `unsettled_ref` visits fid,
slot, interface id and const index beside `TypeId`; the Linker runs it and
the declared-fill check before `Program::finish()`.

**K14 — The fixed prefix never moves, and names never move.** The VM
compares program type ids with the prefix's constants and finds rows by
name id (§Measured M7); the Linker keeps both as they are. The names that
are identity for the VM are three — `DisposalContext`, `Value`, `Tuple` —
plus the member names on fields and enum members; each is a declaration's
or a family's, so `label(key)` spells the same id (K18).

**K15 — Vocabulary.** The intermediate is *the typed IR* (`typed/`); the
pass that makes code of it is *lowering* (`pkg/lower/`); the record is
`PkgCompiledData` (`keyed/`), and the stage that answers it is
`pkg::data::snapshot`; a *template* is answered by
`pkg::templates::typecheck`; the minter is `Linker` (`link/`). *Unit*,
*scope id*, *park*, *carry*, *mirror*, *stub*, and the one-spelling law's
retired keyword name nothing in `rut-compiler`. A module's *module path* is
its file's path under `src/`, spelled `module_path` in every structure that
carries it — `ModuleSource`, `ModuleTree`'s row, `ModuleRow`, the editor's
`Stamp`; *record* names no file. A module's *name* is the stem of its module
path (`ModuleEdges::name_of`) and rides no "path" word; *key* names identity
— `DeclKey`, `TypeKey` — and a module's identity is its module path, never
its name (Phase 8).

**Decisions taken by default** (the author may overturn any before Phase 1):

| # | decision |
|---|---|
| 1 | the kept copy of a duplicated body is the earliest node's (K5) |
| 2 | `DeclId` is `{ kind, idx }` — the node's address, the pair `InPkg<Handle>` carries once it names more than one node kind (`AnyHandle`, `crates/rut-ast/src/ast/handle.rs:199-202`); one arena per kind, so an index alone collides |
| 3 | program function order = packages in topological order × local body order, duplicates skipped |
| 4 | the export snapshot's **read** half moves to the end of the schedule; its **mint** half and the two root bands keep today's positions, so each package's body order is unchanged |
| 5 | module rows keep today's order — the root first, then by the module's name — so no `ModuleId` moves (K11) |
| 6 | `FuncCode.spans` and `pos` are unchanged; a template carries both, computed once by its owner, because only the owner holds the files (§Measured M12) |
| 7 | the name table stays a parameter of the doors that intern |
| 8 | **only an exported generic gets a template.** A generic called inside its own package is typechecked per call site with the concrete substitution, as today |
| 9 | a closed-union exported generic keeps its enumeration (`generic_check::enumerate_closed_unions`) |
| 10 | `ModuleExports` and the `Exported*` rows die; `PkgCompiledData.decls` is their successor |
| 11 | the Linker is crate-private; the root public face stays the 33 names `public_face.rs:16-50` pins |
| 12 | parallel compilation stays unscheduled |
| 13 | **the shadow judge.** In Phases 2 and 3 every body is compiled twice in debug builds — emitted by the walk, lowered from the recorded typed IR — and the two must be equal. It dies at the flip |
| 14 | **no mirrored op enum.** Concrete code is `FuncCode` over the package's own tables; the Linker rewrites its ids in place. During a compile only one table exists, so a local id cannot be mistaken for a program id |
| 15 | a row whose key mentions a `GenericParam` is left out of the snapshot: it is the checker's scratch, and the Linker never sees it |
| 16 | engine mints are lowered in the package whose body calls them. Today the registry on the walk's one `Types` mints each once per program (`asyncfn/mint.rs:276-312`); under K1 each calling package mints its own, so a registry mint's rows are `Engine` and its bodies `Host` — a yield pair, an engine native's `__select*` thunk — and the Linker folds them back to one. A host-async family's rows are the importer's own (`Own`) |
| 17 | bodies nothing references still ship, as dead private functions ship today. The Linker sees every reference, so dropping them is a reachability pass it can grow later (tree shaking); it is not in this plan |
| 18 | the rows a package pushes carry their label — `label` is `Some` on an `Own` or `Engine` row — because a pushed row's key spells no `IdentId`; every other row's label is derived, and no label is interned at the link (K18) |
| 19 | **`ModuleSource.file` is renamed with the rest** (Phase 8): the datum's one spelling is worth 32 struct literals — 5 under `crates/*/src`, 27 under `crates/*/tests` — and three reads (`session/load.rs:211`, `:213`, `:217`). *Record* keeps its other senses: `PkgCompiledData` (K15) and `struct` (the one-record law) |

**K16 — One body per declaration; the call site is the specialization
site.** A non-generic function or method has exactly one body, compiled once
whether private or exported; a call through an interface-typed parameter is
indirect in it. When a call site passes a single concrete type, the callee
may be inlined there and the inlined calls bind directly. That is the only
static dispatch for interface-typed parameters, and it never produces a
second body.

**K17 — What dies, in the change that replaces it.**

| area | what dies |
|---|---|
| graph | `Emitter` and all of `graph/emit.rs`, `Instantiation`, `CompiledPkg.scope` (the parked name world), `take_compiled`/`put_compiled`/`put_node` |
| capability | `TyEmitter`, `ask_ty`, every `emit: &mut Emitter` parameter, `FnCompiler.emit` |
| emission in the walk | every `Op::` construction and every `emit(` under `pkg/body/**` (289 sites in 41 files); they move to `pkg/lower/` |
| placeholder stubs | `reserve_scratch`, `mint_member_stub`, `defer_value`'s `ConstRaw { 0 }`, `scratch_program`, `copy_host_sigs_from`, `Build::scratch`, `Types::rollback` and the check's use of `TypesMark` |
| sink | `ProgramBuild` (`pkg/sink.rs`); `Build::{lend_program}`; `Build` owns the package's code outright |
| keys | `InPkg<T>`, `InstKey` (→ `BodyKey`), the `InPkg<AnyHandle>`-keyed maps on `Types` |
| exports | `ModuleExports`, `ExportedFn`, `ExportedConst`, `ExportedType`, `ExportedIface`, `ExportedInherent`, `ExportedMethod`, `ExportedNamespace`, `ExportedGenericFn`; `pkg/exports.rs`'s `snapshot` position; `ProgramOutput.exports`; the module-name forward door — `module_ids`, `ns_module_path` (`pkg/bind.rs`; `ns_name_segments` once Phase 8 has landed) — and `BoundDep.records` (`module_paths` once Phase 8 has landed) |
| type asks | `Emitter::instantiate` and the three `ask_ty` sites; the carried-row placement in `pkg/bind.rs` |
| graph | the import-site/site-less collection split in `ProgramGraph::collect` |
| origins | `Inst.iface_origins`; the call site's origin minting (`pkg/body/call/free.rs:249-270`, `call/inline.rs:325-331`, `call/free.rs:394-418`); the per-parameter origin binding at a body's start (`pkg/body/compile.rs:338-341`); the call-site-shaped skip in `roots::private` (`pkg/roots.rs:173-186`); the inliner's refusal of interface-typed callees (`pkg/body/call/inline.rs:434-443`). Origin counting on LOCAL bindings stays (`pkg/body/fn_scope.rs:29-34`) |
| proofs | `unsettled_id` (→ `unsettled_ref`) |
| module tree (Phase 8) | the stored stem (`ModuleTree`'s `Node.key`), `by_key`, `row_of_key` (→ `row_of_stem`), `ModuleEdges::key_of` (→ `name_of`), `ModuleTree::key` and `segments` (→ `name`, `name_segments`, derived), `PkgFiles::key` (→ `name`), the editor's first-wins-by-stem row and its own duplicate count (`own_records` → `own_module_paths`) |
| the module path's spelling (Phase 8) | `ModuleTree::record` and `Node.record` (→ `module_path`), `ModuleSource.file` (→ `module_path`), the editor's `Stamp.record` and `check.rs`'s `record` (→ `module_path`), `record_of` (→ `module_path_of`), `BoundDep.records` (→ `module_paths`); the stem's "path" words — `fn module_path` (`pkg/exports.rs:999` → `name_segments`), `ns_module_path` (`pkg/bind.rs:1181` → `ns_name_segments`), `Stamp.mod_path` (→ `module_name`), `check.rs`'s `mod_path` and `doc_mod_path` (→ `module_name`, `doc_module_name`); the word *record* for a file in the code's comments, `AGENTS.md` and the book |
| type rows (K18) | `RutType.inst` and `types::Inst` (`crates/rut-ir/src/types/kind.rs:128-136`); the `inst` arm of `RutType::for_each_type_id` (`crates/rut-ir/src/program/walk.rs:104-109`); `TypeTable::intern`'s scan on `(name.id, inst, kind)` (`crates/rut-ir/src/types/table.rs:103-110`); the seven label renders where the row is made (`pkg/state/composing.rs:111`, `:125`, `:145`, `:158`, `:185`, `:196-214`, `pkg/resolve/inst.rs:386-393`); `TypeEntry.row` |
| tests | `emit_instantiation.rs`'s "beside its owner" order pins and its `row.inst` read (`:156-166`); `type_sites.rs`'s `inst: Some` row (`:122-131`); `modules.rs:226`; the nine `compile_bytes` digests (re-pinned from Phase 5 on, each with its declared delta) |

**K18 — A laid type row is a key and a kind.** `TypeEntry { key, kind,
label }`: the `kind` is what the type is, the key is who it is, and nothing
else about a type is stored. A row's label is derived from its key by one
function, and so is its provenance: `RutType.inst` dies, and a reader that
today asks a row's `inst` asks `Types::key_of`. The rows a package pushes
are the one exception — their key spells no label, so they carry it
(§Expected behaviour, "The type row").

## Ground truth

Cited on `2e2a7317`, the base. *(survey)* marks a citation first read by a
read-only survey pass; every one was re-read on the landed tree.

1. **The walk mints one table and one sink.** `graph/walk.rs:34-68`;
   `Types::new()` and `ProgramBuild::new()` at `:64-65` are the only
   production sites (*survey*).
2. **A compile borrows them.** `pkg/pipeline.rs:49-63`; `Build.program:
   &'r mut ProgramBuild` at `pkg/build.rs:51`; `lend_program` `:82-83`.
3. **The ask.** `graph/emit.rs:72-134` (`instantiate`), `:141-154` (`emit`),
   `:174-267` (`compile_body`), `:272-402` (`compile_body_inner`); the
   body-ask sites `foreign_generic.rs:205`, `foreign_struct.rs:373`,
   `trait_static.rs:452-453` and `:504`, `member.rs:78-81`, `mono.rs:259`;
   the type-ask sites `resolve/inst.rs:216`, `:264`, `resolve/ty.rs:217`
   (*survey* for the site list).
4. **The parked name world.** `CompiledPkg { pkg, scope, exports }`
   `graph/program.rs:42-46`; `take_compiled` `:159-171`.
5. **Why the interner is a parameter.** `pkg/state/mod.rs:214-220`: "two
   compiles intern at once during a nested emission".
6. **Keys today.** `filed.rs:52-58`; `pkg/state/mono.rs:63-67`;
   `pkg/state/mod.rs:102-108`.
7. **Export rows carry program ids.** `crates/rut-ir/src/program/exports.rs:22-214`
   (*survey*); no reader outside `rut-compiler`/`rut-ir` (*survey*).
8. **Id carriers.** `Op::map_type_ids` `program/walk.rs:121-195` (13
   carriers); `Call.func`, `MakeClosure.func`; `CallI.slot` `ops/op.rs:289-298`;
   `Const.k`; `TyKind::IfaceObj.iface_id` `types/kind.rs:90-96`; the walk
   visits `TypeId`s only, `program/walk.rs:277-347` (*survey*).
9. **Boot rows are fixed.** `types/table.rs:7`, `types/boot.rs:51-58`,
   `pkg/state/mod.rs:223` (*survey*).
10. **`intern` is a scan keyed on `(name.id, inst, kind)`; `push` never
    dedups.** `types/table.rs:103-119` (*survey*).
11. **`finish`.** `graph/emit.rs:572-694` (declared-fill check `:629-672`,
    `unsettled_id` `:677`, `p.finish()` `:689`); `Program::finish`
    `program/finish.rs:18-64`; `unsettled_id` `program/walk.rs:354-362`
    (*survey* for rut-ir lines).
12. **Spans carry a package-local module index.** `program/code.rs:49-51`
    (*survey*), written at `pkg/body/code.rs:243-246`; no reader needs the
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
17. **The landed vocabulary** (cited on `2e2a7317`, the base).
    `ModuleSource { text, file }` (`mods/mod.rs:42`; its `file` is the module
    path, which Phase 8 renames `module_path`), `key_of` (`:142`; Phase 8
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
20. **The gates that pin today's shape.** `capsule_gate.rs:19-37`
    (`CAPSULES[17]`), `:303-316` (`FN_COMPILER_FIELDS[12]`, including
    `emit`); `pkg_pipeline_gate.rs:288,302,400` (the `graph/emit.rs`
    exceptions); `stage_tree_gate.rs:40-53` (`PKG_FILES[11]`,
    `PKG_DIRS[5]`), `:332-409` (`RETIRED_SPELLINGS[73]`);
    `public_face.rs:16-50` (33 names), `:84-113` (internal files);
    `word_gate.rs:27-49` (`RETIRED[21]`, including `linker` and `link::`);
    `body_home_gate.rs:31-260` (`INVENTORY[57]`) (*survey*).
21. **Pins that move.** `compile_bytes.rs:347-412` (nine digests);
    `emit_instantiation.rs:183,212,262,380,428`;
    `final_id_falsifiers.rs:125,177,222`; `modules.rs:226`
    (*survey*).
22. **`GraphOutput` is spelled by field literal in 62 test files**
    (59 in `rut-driver`, 3 in `rut-compiler`) — its fields do not change
    (*survey*).
23. **rut-lsp reads `.graph.diags` and the module laws, never
    `.program`** (`feature/check.rs:256-268`) (*survey*).
24. **A stage's `Err` with no diagnostic is silent.**
    `pkg/pipeline.rs:81-84` turns it into empty exports; with
    `pkg/body/member.rs:78-81` this is the shape behind an observation made
    this session (a dependency's exported generic with a broken body let a
    program link with no diagnostics and no offer). K6 closes it: the
    template is typechecked by the owner and its diagnostics are the owner's.
25. **Body keys, node addresses, and the mints' registry.** `FnKey`
    (`pkg/state/mono.rs:9-28`): `Free`, `Method`, `Lambda`, `AsyncBlock`
    — a node under its package — and `HostThunk(Name)`, "keyed by its
    registration string: unique program-wide", which keys a declared
    host row's thunk, an engine native's (`body/intrinsic/api.rs:144`),
    an engine yield pair's two bodies (`asyncfn/engine.rs:91-175`,
    `:191-280`) and a host-async family's (`asyncfn/host.rs:149-240`).
    `InstKey.args` is the substitution's types in the environment's
    order (`pkg/mono.rs:50-58`); a lambda's and a block's `Inst` carries
    `env.subst()` (`body/closure.rs:115-145`, `asyncfn/block.rs:167-174`).
    The start wrapper is `ensure_async_start` (`asyncfn/start.rs:24-29`),
    with one caller (`pkg/exports.rs:255`). `AnyHandle` is `{ kind, idx }`
    — "never a handle into the wrong arena"
    (`crates/rut-ast/src/ast/handle.rs:11-16`, `:199-202`). The mints are
    memoized on `Types`' registry: `sleep_is_minted`,
    `select2_is_minted`, `select_all_is_minted`, `completer_is_minted`
    (`asyncfn/mint.rs:276-312`), `host_layout_of` and `crossed_layout_of`
    per `(module, name)` (`asyncfn/host.rs:88-92`, `asyncfn/start.rs:137`).
    Twelve `push_row(` sites under `pkg/`: a parameter's row
    (`pkg/state/types.rs:76`), the engine futures' (`asyncfn/engine.rs:34`,
    `:58`, `:466`, `:481`), an own async function's (`asyncfn/mint.rs:399`,
    `:434`), an imported async function's (`asyncfn/host.rs:127`,
    `asyncfn/start.rs:149`, `:171`), a capture cell's
    (`body/capture.rs:125`) and the `Future<T>` frame view's
    (`pkg/resolve/ty.rs:185`).
26. **The module tree, read for Phase 8.** `Node { key, record, reexports }`
    and `by_key` (`module_tree.rs:33-42`, `:70-76`); `add_row` lays or
    reuses a row by the stem (`:122-140`); `row_of_key` (`:195-197`); the
    re-export walks read `by_key` (`:244`, `:258`, `:277`). A repo-wide grep
    for `.key(`, `.segments(`, `.record(`, `.row_of_key(` and
    `ModuleEdges::key_of` answers 82 non-test sites: 68 under
    `crates/rut-compiler/src`, 14 under `crates/rut-lsp/src`. Three of the 68
    are identity or order (`graph/program.rs:264`, `session/load.rs:211`,
    `session/files.rs:49`); eight are dead by Phase 6 (`graph/emit.rs:475-476`,
    `pkg/bind.rs:833`, `pkg/exports.rs:114`, `:131`, `:148`, `:178`, `:1002`);
    the other 57 change by a rename at most (`.key(` and `.segments(` become
    `.name(` and `.name_segments(`). The `.record(` reads are 19 lines in 11
    files under `crates/rut-compiler/src`, from `pkg/state/types.rs:1258` to
    `graph/walk.rs:408`. In the editor eight sites are lookups
    (`feature/completion/paths.rs:382`, `feature/hover/render.rs:465`,
    `resolve/exports.rs:183`, `resolve/mods.rs:137`, `:173`,
    `resolve/scope.rs:277`, `:614`, `resolve/walk.rs:133`) and the row → file
    door matches the stamp's name (`resolve/mods.rs:45-57`, `:129-142`,
    `:177-179`). Under `crates/*/tests` only
    `crates/rut-compiler/tests/module_tree_builder.rs` names a door (22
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
    path — the segments as the exports spell them" (`pkg/exports.rs:998-1006`,
    15 calls), `ns_module_path` (`pkg/bind.rs:1181`, `:830`), the editor's
    `Stamp.mod_path` — "the module key" (`world/mod.rs:102-104`) — and 15
    more lines under `crates/rut-lsp/src` (`load/prelude.rs:76-112`,
    `feature/check.rs:97-159`, `feature/analysis.rs:244`,
    `feature/completion/auto_import.rs:102`, `resolve/mods.rs:49-164`,
    `resolve/walk.rs:441`): 18 lines under `crates/rut-compiler/src`, 19
    under `crates/rut-lsp/src`. `ModuleSource.file` is built at 32 struct
    literals — 5 under `crates/*/src` (`mods/mod.rs:53`, `mods/edges.rs:365`,
    `rut-lsp/src/feature/check.rs:387`, `rut-driver/src/builtin.rs:147`,
    `rut-wasm/src/lib.rs:486`) and 27 under `crates/*/tests` (24 in 20 files
    of `crates/rut-driver/tests/`, `crates/rut-compiler/tests/parsed_once.rs:24`
    and `identity_load.rs:15`, `crates/rut-cli/tests/member_values.rs:29`) —
    and read at `session/load.rs:211`, `:213`, `:217`. In tests the stem is a
    path in four names and one binding (`crates/rut-driver/tests/mods.rs:411`,
    `:2122`, `:2246`, `crates/rut-lsp/tests/deps.rs:638`,
    `crates/rut-lsp/tests/common/mod.rs:948-952`); no stamp field there is
    spelled `record:` or `mod_path:`. The book says *record* for a file once
    — "A module's identity is its record's path under `src/`"
    (`docs/src/reference/modules-and-visibility.md:76-78`); AGENTS.md says it
    at `:205`, `:293`, `:375`, `:385`, `:604`, `:935`, and its node law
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
    `pkg/body/call/trait_static.rs:392`,
    `crates/rut-ir/src/program/walk.rs:104-105` and
    `crates/rut-ir/src/types/table.rs:105`. Two tests touch it:
    `crates/rut-driver/tests/emit_instantiation.rs:156-166` (reads
    `row.inst`) and `crates/rut-ir/tests/type_sites.rs:122-131` (plants an
    `inst`). A crossable row's label is rendered at seven sites
    (`pkg/state/composing.rs:111`, `:125`, `:145`, `:158`, `:185`,
    `:196-214`, `pkg/resolve/inst.rs:386-393`) and a pushed row's at its
    own (`pkg/state/types.rs:73-74`, `asyncfn/start.rs:170`,
    `asyncfn/mint.rs:398`, `:433`, `body/capture.rs:119-122`,
    `pkg/resolve/ty.rs:184`).

---

## Contracts (binding across tasks and crates)

```rust
// crates/rut-compiler/src/typed/ir.rs — the typed IR (rules T1–T4)
pub(crate) struct TypedIr {
    pub params: Vec<Binding>,          // the parameters, in order: a binding id and its type
    pub ret: TypeExpr,
    pub nodes: Vec<Node>,              // an arena; a child is a NodeId pushed after its parent's mark
    pub body: NodeId,
    pub spans: Vec<ModuleFileSpan>,    // one per node
    pub pos: Vec<(u32, u32)>,          // one per node, resolved by the owner
}
pub(crate) struct Node { pub kind: Kind, pub ty: TypeExpr }
pub(crate) enum Kind { /* exactly one variant per row of the inventory table (§Expected behaviour) */ }
pub(crate) const KINDS: &[&str];       // the inventory, spelled once; typed_vocab.rs pins it to the AST's forms
impl TypedIr {
    /// the only transformation a template undergoes: `GenericParam` leaves become the arguments' keys
    pub(crate) fn substitute(&self, params: &[IdentId], type_args: &[TypeKey]) -> TypedIr;
}
/// a type as the typed IR sees it: a `TypeKey` whose leaves may be a parameter
pub(crate) type TypeExpr = TypeKey;

// crates/rut-compiler/src/pkg/body/recorder.rs — the Recorder capsule (the stage-capsule law)
pub(crate) struct Recorder { /* ir, the mark stack — private */ }
impl Recorder {
    pub(crate) fn mark(&mut self) -> Mark;
    /// push a node whose children are the nodes pushed since `mark`
    pub(crate) fn node(&mut self, kind: Kind, ty: impl Into<TypeExpr>, mark: Mark, at: ModuleFileSpan) -> NodeId;
    pub(crate) fn finish(self, params: Vec<Binding>, ret: impl Into<TypeExpr>, body: NodeId) -> TypedIr;
}

// crates/rut-compiler/src/keyed/key.rs
pub(crate) struct DeclId { pub kind: NodeKindId, pub idx: u32 }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct DeclKey { pub pkg: Spec, pub module: ModuleId, pub decl: DeclId }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeKey { /* the shape in §Expected behaviour */ }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct IfaceKey { pub decl: DeclKey, pub type_args: Vec<TypeKey> }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum BodyKey { Decl { decl: DeclKey, type_args: Vec<TypeKey> }, AsyncStartWrapper(DeclKey), Host(Box<str>) }
pub(crate) struct LocalDecl(pub u32); pub(crate) struct LocalTy(pub u32);
pub(crate) struct LocalFn(pub u32);   pub(crate) struct LocalIface(pub u32);

// keyed/mod.rs
/// one module row: the module's MODULE PATH — its file's path under `src/`
/// (`index.rut`, `a/b.rut`, `a/b/index.rut`), the row's identity; row 0 the
/// root. The stem is the module's NAME — `ModuleEdges::name_of` of it,
/// derived when source spells it; never an identity (K11)
pub(crate) struct ModuleRow { pub module_path: Box<str> }
pub(crate) struct PkgCompiledData { /* the record in §Expected behaviour */ }
pub(crate) struct DeclEntry { pub key: DeclKey, pub name: Name, pub vis: Vis, pub kind: DeclKind }
pub(crate) enum DeclKind {
    Struct { generics: Vec<IdentId>, fields: Vec<FieldRow>, impls: Vec<IfaceKey>, requires: Vec<Bound> },
    Enum { generics: Vec<IdentId>, members: Vec<(Name, i64)> },
    Interface { generics: Vec<IdentId>, methods: Vec<MethodSig> },
    Function { generics: Vec<IdentId>, params: Vec<TypeExpr>, ret: TypeExpr, is_async: bool,
               linkage: Linkage, host: Option<Box<str>>, start: Option<LocalFn>, requires: Vec<Bound> },
    Const { ty: TypeExpr, bits: u64 },
}
pub(crate) struct FieldRow { pub name: Name, pub vis: FieldVis, pub is_const: bool, pub ty: TypeExpr }
pub(crate) struct MethodSig { pub name: Name, pub generics: Vec<IdentId>, pub params: Vec<TypeExpr>, pub ret: TypeExpr,
                              pub is_async: bool, pub body: Option<BodyKey> }
/// a laid type row (K18): `label` is Some on a pushed row only
pub(crate) struct TypeEntry { pub key: TypeKey, pub kind: TyKind, pub label: Option<Name> }
pub(crate) struct IfaceEntry { pub key: IfaceKey, pub desc: IfaceDesc }
pub(crate) enum BodyEntry { Defined(FuncCode), Foreign(BodyKey) }
pub(crate) struct Instantiation { pub generic: LocalDecl, pub arguments: Vec<LocalTy>, pub body: LocalFn }
pub(crate) struct Template { pub decl: LocalDecl, pub params: Vec<IdentId>, pub ir: TypedIr }

// pkg/state/keys.rs — the Keys capsule
pub(crate) struct Keys { /* TypeId <-> TypeKey, both directions — private */ }
impl Types {
    pub(crate) fn key_of(&self, ty: TypeId) -> TypeKey;
    /// the two doors where a row enters: the site that makes the row names its key (K18)
    pub(crate) fn intern_row(&mut self, row: RutType, key: TypeKey) -> TypeId;
    pub(crate) fn push_row(&mut self, row: RutType, key: TypeKey) -> TypeId;
    /// the one crossing door for types
    pub(crate) fn place(&mut self, deps: &[BoundDep<'_>], key: &TypeKey) -> TypeId;
}

// keyed/label.rs — the label law (K18): the one spelling of a row's name from its key
impl TypeKey { pub(crate) fn label(&self, deps: &[BoundDep<'_>]) -> Name; }

// pkg/lower/mod.rs — the lowering pass (K8)
pub(crate) struct Lowerer<'g> { /* deps, Code, the frame, Captures, Splice, Weave, the loop stack — private */ }
impl Lowerer<'_> {
    /// the one crossing door for members
    pub(crate) fn member(&mut self, ty: TypeId, name: IdentId) -> Option<MemberKey>;
}
/// one body: typed IR with every type concrete -> code over the tables in hand
pub(crate) fn body(deps: &[BoundDep<'_>], types: &mut Types, build: &mut Build, names: &mut Interner,
                   ir: &TypedIr, shape: FuncShape) -> TcResult<()>;

// graph/inputs.rs — what the graph hands a package compile: today's names, carrying data
pub(crate) struct CompileInputs<'g> { pub deps: Vec<BoundDep<'g>>, pub imports: ImportIndex }
pub(crate) struct BoundDep<'g> { pub data: &'g PkgCompiledData, pub kind: DepKind }
impl<'g> BoundDep<'g> {
    /// the dependency whose table holds `key`
    pub(crate) fn owner_of(deps: &[Self], key: &TypeKey) -> Option<&'g PkgCompiledData>;
    /// the template of the generic `decl`, from whichever dependency declares it
    pub(crate) fn template_of(deps: &[Self], decl: &DeclKey) -> Option<(&'g Template, usize)>;
}
impl ProgramGraph<'_> {
    /// a node's dependencies' data, borrowed — a compile's only view of another package
    pub(crate) fn inputs_of(&self, node: usize) -> CompileInputs<'_>;
}

// pkg/templates.rs
pub(crate) fn typecheck(scope: &PkgScope, names: &mut Interner, types: &mut Types, build: &mut Build) -> TcResult<Vec<Template>>;
pub(crate) fn specialize(deps: &[BoundDep<'_>], types: &mut Types, build: &mut Build, names: &mut Interner,
                         tpl: &Template, type_args: &[TypeKey], at: ModuleFileSpan) -> TcResult<u32>;

// pkg/data.rs — the compile's read half (the snapshot)
pub(crate) fn snapshot(pkg: &Pkg, scope: &PkgScope, types: &Types, build: &Build,
                       templates: Vec<Template>) -> PkgCompiledData;

// link/mod.rs
pub(crate) struct Linker<'w> { /* the graph, the three numberings, the per-package numberings — private */ }
struct Numbering { types: Vec<TypeId>, fns: Vec<u32>, ifaces: Vec<u32>, consts: Vec<u32> }
impl<'w> Linker<'w> { pub(crate) fn link(graph: &'w ProgramGraph<'w>, root: &Spec) -> Result<Program, Vec<Diag>>; }

// graph/
pub(crate) fn compile_pkgs(table: &PackageTable, root: &Spec, names: &mut Interner) -> GraphOutput;
impl ProgramGraph { pub(crate) fn of_manifests(table: &PackageTable, root: &Spec) -> Result<ProgramGraph<'_>, Vec<Diag>>; }


// crates/rut-ir
pub(crate) enum Ref<'a> { Fn(&'a mut u32), Slot { iface: &'a mut u32, method: u16 }, Const(&'a mut u32) }
impl Op { pub fn map_refs(&mut self, f: &dyn Fn(Ref)); }             // beside map_type_ids
impl TyKind { pub fn map_ids(&mut self, ty: &dyn Fn(TypeId) -> TypeId, iface: &dyn Fn(u32) -> u32); }   // beside for_each_type_id
impl IfaceDesc { pub fn map_type_ids(&mut self, f: &dyn Fn(TypeId) -> TypeId); }
impl Program { pub fn unsettled_ref(&self) -> Option<(String, u32)>; }   // replaces unsettled_id
```

Names this plan coins, defined once:

- **the typed IR** — `typed/`: the typecheck half's output, the lowering
  pass's input, and the form an exported generic's body crosses in.
- **lowering** — `pkg/lower/`: the pass that turns typed IR with concrete
  types into code; the only place code shape is decided.
- **to place** — `Types::place`: a key becomes a row of the table in hand.
- **to specialize** — `(Template, arguments) → TypedIr` by substitution,
  then one lowering.
- **generic · type template · template · instantiation** — defined once, in
  §Expected behaviour "Templates": a generic is a declaration; a template
  is the typed IR of an exported generic's body.
- **`CompileInputs` and `BoundDep`** — today's names, kept (`graph/inputs.rs`):
  what the graph hands a package compile. A `BoundDep` now carries its
  dependency's whole `PkgCompiledData` by reference instead of an export
  view. This is a compile's only view of another package; this plan has no
  session-wide world type.
- **a foreign entry** — `BodyEntry::Foreign`: a body entry with a key and
  no code, a reference to a body another package compiled. The word is the
  one-spelling law's (`one_spelling_gate.rs`); the retired keyword names
  nothing.

---

## Phases

Each phase leaves every gate green. "The bytes do not move" means every one
of the nine `compile_bytes.rs` digests and every existing test passes
unchanged; it is the judge of Phases 1–4, and it is what makes the split
safe to land in four steps. Phase 5's judge is
stated there: the results do not move.

### Phase 0 — Re-check the base (no code moves)

**Done once, after the rebase onto `2e2a7317`.** Every citation in this plan
was re-read on the landed tree, every count re-run, and the items M1 and M4
marked unverified were settled by reading (§Measured facts). The re-read also
corrected five citations that had been wrong before the landing.

Before Phase 1 starts, repeat only what time has moved:

1. If `main` has advanced past `2e2a7317`, re-cite what the new commits
   touched under `crates/`; leave the rest.
2. Confirm the inventory is still the 25 `ExprRef` and 11 `StmtRef` forms
   (§Measured M14); a new form joins the inventory table before Phase 1.

**Exit.** The tree is clean and the citations name the tree in hand.

### Phase 1 — Record: the typed IR shadows the walk (the bytes do not move)

**Law in this phase:** K7's shape. The walk is untouched where it emits; it
gains a second output.

**Task A — the vocabulary.** Scope: `crates/rut-compiler/src/typed/**`
(new), `src/lib.rs` (one `mod typed;`),
`crates/rut-compiler/tests/typed_vocab.rs` (new), and the gate lists that
enumerate files (`stage_tree_gate.rs`, `public_face.rs:84-113`).

1. `typed/ir.rs` per §Contracts. `TypeExpr` is an alias in this file:
   `pub(crate) type TypeExpr = TypeId;` now — the table is still the
   walk's one table — and `TypeKey` from Phase 6 on.
2. `Kind` has exactly one variant per row of the inventory table. Each
   variant's fields are what that row's "the node carries" column says.
3. `typed_vocab.rs`: (1) a source gate — `typed/` names no `Op`, `Reg`,
   `Label`, `Doc` or `Ast`; (2) the inventory is the AST's — the test reads
   the `ExprRef` and `StmtRef` declarations as text
   (`crates/rut-ast/src/ast/expr/mod.rs`) and asserts every variant has a
   row; (3) ``substitute` replaces `GenericParam` leaves and nothing else.

**Task B — the recording.** Scope: `crates/rut-compiler/src/pkg/body/**`,
`crates/rut-compiler/tests/{capsule_gate,body_home_gate}.rs`,
`crates/rut-driver/tests/typed_ir.rs` (new).

1. `pkg/body/recorder.rs`: the `Recorder` capsule. Add
   `("pkg/body/recorder.rs", "Recorder")` to `CAPSULES` and the field
   `recorder` to `FnCompiler`, appended last (`FN_COMPILER_FIELDS` 12 →
   13); `INVENTORY` gains the file.
2. **The wrapping recipe.** Each `compile_*` that owns an inventory row
   becomes a thin wrapper; its old body is renamed `*_inner` and **not
   edited**, so emission cannot move:

   ```rust
   // before
   fn compile_binary(&mut self, h, e, want) -> TcResult<Reg> { /* typecheck, pick the op, emit */ }
   // after
   fn compile_binary(&mut self, h, e, want) -> TcResult<Reg> {
       let m = self.recorder.mark();
       let r = self.compile_binary_inner(h, e, want)?;
       let (kind, ty) = self.binary_node(e, &r);       // what the walk resolved
       self.recorder.node(kind, ty, m, sp);
       Ok(r.value)
   }
   ```

   `*_node` reads only what the walk already computed: the types of the
   operands and the result, the resolved targets (a free fn's key, a
   concrete member's key, an intrinsic id, an interface and method under a
   bound), and for `Lambda` the captured and assigned sets from
   `captures.pre_pass` (`pkg/body/compile.rs:303-312`).
3. **The openness rule.** A node is recorded where the walk knows its type,
   and it is **open** — its dispatch or field index left unset — exactly
   when the type it depends on mentions a parameter
   (`types.mentions_placeholder`, `pkg/state/types.rs:335`).
4. Apply the recipe to the 11 statement arms (`pkg/body/stmt.rs`), the 25
   expression forms (`pkg/body/expr.rs:18`, `:79`), and the sub-compilers
   that own a kind: `ops.rs` (operators, the `==` law), `assign.rs`,
   `lit.rs`, `record.rs`, `slice.rs`, `fstr.rs`, `closure.rs`, `loop.rs`,
   `when.rs`, `block.rs`, `fn_scope.rs`, `call/*.rs`, `intrinsic.rs`,
   `intrinsic/api.rs`, `asyncfn/*.rs`.
5. `typed_ir.rs` pins the recorded tree of seven fixtures, one per family:
   a binary, a method call, a lambda with captures, a for-of, a when, an
   f-string, and a generic body recorded with its dispatch open.

**Judge.** Every existing test passes; all nine digests unchanged.

### Phase 2 — Lower: the second half, proven equal (the bytes do not move)

**Law in this phase:** K8. The lowering pass is built beside the walk, and
every body is compiled both ways.

**Task A — the lowering pass.** Scope: `crates/rut-compiler/src/pkg/lower/**`
(new), `crates/rut-compiler/tests/{capsule_gate,stage_tree_gate,body_home_gate,public_face}.rs`.

1. The tree, one file one concern:

   ```text
   pkg/lower/
   ├── mod.rs        the Lowerer capsule and `body` — the per-body driver
   ├── frame.rs      a binding -> a register or a cell (D13)
   ├── expr.rs       literals, paths, operators, casts, index, field, tuple, record, arrays, maps, f-strings
   ├── stmt.rs       let, assign, if, when, loops, return
   ├── call/         free · method (the ladder, D9/D10) · intrinsic (D5's expansions) · host · iface · fn_value · inline (D16)
   ├── lambda.rs     closures and the capture cells (D13)
   ├── async/        weave · await · block (D18) — from pkg/body/asyncfn/
   └── opt/          from pkg/body/opt/, unchanged: it runs inside Code::finish
   ```

2. **The move, not a copy.** For each row of M1's table: the lines it
   cites are cut out of the walk's `compile_*_inner` and pasted into the
   `lower_*` that owns the node. Their inputs change in exactly two ways:
   an AST node becomes a typed-IR node, and a fact the walk resolved on the
   fly is read off that node. The row's K-number names the decision the
   moved lines make.
3. **The order of work** — each step's functions are exercised by Task B's
   shadow the moment they exist:
   1. the driver, the frame, literals, paths, locals, `return` (D1, D6, D7);
   2. operators, casts, field, index, assignment (D2–D5, D11);
   3. free, inherent, host and fn-value calls (D8);
   4. the method ladder, bound and union members, devirtualization (D9,
      D10) and the lowering's `member` door;
   5. the intrinsic expansions and their branch layouts (D5);
   6. blocks, if-values, when (D12, D14);
   7. loops (D15); lambdas and promotion (D13); the inliner (D16);
   8. async: function, method, host, block, await (D18) — the weave's AST
      reads become typed-IR reads.
4. **The capsules.** `Code` moves from `FnCompiler` to `Lowerer`, and so do
   `Splice` and `Weave`; their `CAPSULES` rows move with them. `Captures`
   splits: the pre-pass that computes the captured and assigned sets stays
   with typecheck and records them on the `Lambda` node; the cell
   allocation moves to `lower/lambda.rs`. `Flow`'s loop-label stack and
   definite-return flag move; its module and span stay. `CAPSULES` and
   `FN_COMPILER_FIELDS` are re-pinned at each step.
5. **`Lowerer::member`** (K9's door): an own type answers from the scope's
   member doors (`find_inherent_member`, `builtin_impl`,
   `pkg/resolve/bounds.rs:41`, `pkg/scope/foreigns.rs:244`); Phase 6 adds
   the placed-type arm.

**Task B — the shadow.** Scope: `pkg/body/compile.rs`, `pkg/mono.rs`.

- After `FnCompiler::compile` places a body at `fid`, `drain`
  (`pkg/mono.rs:113-153`) runs `lower::body` on the recorded typed IR into
  a private `Build`, then:

  ```rust
  debug_assert_eq!(lowered, emitted,
      "lowering from the typed IR differs from the walk: {fn} at pc {pc}: {op_a} vs {op_b}");
  ```

  `FuncCode` already derives `PartialEq` (whole-`Program` equality is a
  pin today, `param_trait_impls.rs:215-232`).

**Judge.** **Every existing test is a differential**: a mismatch fails the
test that compiles that body and names the site. Exit when the corpus is
green in debug: `rut-driver`'s suites, `rut-compiler`'s, the examples'
suites, `book_blocks`. The digests are unchanged — the walk still produces
the shipped code in this phase.

### Phase 3 — Flip: the walk stops emitting (the bytes do not move)

**Law in this phase:** K7, K8. One path: typecheck → typed IR → lowering.

1. For each `compile_*_inner`: delete every `Op::` construction and every
   `emit(`; the function returns what it resolved — its value's node and
   its type — instead of a register. `FnCompiler` loses `code`, `splice`
   and `weave`.
2. `drain`: typecheck (which records the typed IR) → `lower::body` → the
   body is placed by `Code::finish`, as today. The shadow assertion is
   deleted with the first half.
3. Async: `compile_async_fn` typechecks the body to typed IR, then
   `lower::async::function` weaves from it; the start wrapper, the host
   families and the engine pairs are lowered where they are minted today.
4. Gates: `crates/rut-compiler/tests/keyed_law.rs` gains the source rule
   "no `Op::` under `pkg/body`" (acceptance 3); `body_home_gate.rs`'s
   `INVENTORY` is re-pinned to the new tree; `pkg_pipeline_gate.rs`'s rules
   on `drain` and `build_vtables` are re-read against the new call sites.

**Judge.** Every existing test passes; all nine digests unchanged — which
Phase 2's shadow already established on the same corpus.

### Phase 4 — Templates: the ask dies (the bytes do not move)

**Law in this phase:** K6, K9's type half, decision 8. The table is still
the walk's one table; only who compiles an instantiation, and from what,
changes.

**Task A — typecheck and specialize.** Scope: `pkg/templates.rs` (new, from
`pkg/generic_check.rs`), `pkg/roots.rs`, `pkg/mono.rs`, `pkg/body/**` (the
call sites), `pkg/resolve/{inst,ty}.rs`, `pkg/state/**`, `graph/**`.

1. `templates::typecheck` replaces `generic_check::check`
   (`pkg/generic_check.rs:147-257`): for each root of `roots::templates` the
   walk typechecks the body with the parameters bound to their `#<param>` rows
   and records typed IR.
   Nothing is emitted, so no stub is minted: `reserve_scratch`
   (`pkg/sink.rs:202-220`), `mint_member_stub` (`:278-303`),
   `defer_value`'s stub (`pkg/body/widen.rs:34-38`), the stub lanes of
   `call/placeholder.rs`, and `Build::scratch`, `scratch_program`,
   `copy_host_sigs_from` lose their last callers and die. The check's
   diagnostics are the walk's, as today. `enumerate_closed_unions` moves
   unchanged.
2. `templates::specialize` — `ir.substitute(params, type_args)`, then
   `lower::body`. The six body-ask sites call it: `call/foreign_generic.rs:205`,
   `call/foreign_struct.rs:373`, `call/trait_static.rs:452-453` and `:504`,
   `body/member.rs:78-81` (which today swallows its `Err`),
   `pkg/mono.rs:259`.
3. The three type asks (`resolve/inst.rs:216`, `:264`, `resolve/ty.rs:217`)
   lay the row locally from the owner's template row by substitution — the
   `scratch_foreign_inst` path (`inst.rs:288-355`) generalized to concrete
   arguments — so the consumer also runs the checks that path skips today
   (`inst.rs:224-236`, §Measured M4).
4. `Emitter::{emit, instantiate, compile_body, compile_body_inner}`,
   `TyEmitter` and `ask_ty` die; `emit` leaves every stage signature (the
   list in §Ground truth 3); a compiled node carries its templates instead
   of a parked scope; `Build::lend_program` and `Types::rollback` die with
   their last callers.

**Task B — tests.** `crates/rut-driver/tests/templates.rs` (new):
`a_specialized_body_equals_the_directly_compiled_one` — judged by the
frozen digests `bytes_generic_struct_with_methods`,
`bytes_generic_fn_and_method_called` and `bytes_cross_pkg_generic_method`;
`a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer`;
`a_lambda_inside_a_generic_specializes_per_enclosing_substitution`
(`closure.rs:115-145`);
`an_async_block_inside_a_generic_body_specializes_with_the_enclosing_substitution`
— today its frame is woven with an empty substitution, so a type spelled
with the parameter inside the block resolves to the error row
(`asyncfn/weave.rs:490-502`, §Measured M1); the typed IR carries the
parameter as a key, so the specialization lowers it.

**Judge.** All nine digests unchanged; `emit_instantiation.rs`'s order pins
pass unchanged — the specialization happens exactly where the ask happened;
`final_id_falsifiers.rs:125` and `:222` pass unchanged and `:177` is
re-pinned (a template leaves nothing in the program).

### Phase 5 — One body per declaration (the results do not move)

**Law in this phase:** K16. What a body is keyed by becomes final before the
Linker is built: a declaration and, for a generic, its type arguments.

**Task A — every non-generic body is an eager root, and the call site
specializes.** Scope: `pkg/roots.rs`, `pkg/body/call/{free,inline,path}.rs`,
`pkg/body/compile.rs`, `pkg/state/mono.rs`, `pkg/mono.rs`.

1. `roots::private` loses its exception: the `boxed` test and its
   `continue` (`pkg/roots.rs:173-186`) are deleted, so a private function
   with an interface-typed parameter is compiled exactly like an exported
   one — once, as a plain root. From then on every private non-generic body
   is checked, called or not.
2. A call site no longer mints an origin list. The `iface_origins` loop at
   `pkg/body/call/free.rs:249-270` and its twins (`call/inline.rs:325-331`,
   `call/free.rs:394-418`) are deleted; every non-generic callee is asked
   for as `Inst::plain`. `Inst.iface_origins` dies.
3. A body's parameters bind untracked: the `param_origins` drain at
   `pkg/body/compile.rs:338-341` is deleted. Inside the one body, a call
   through an interface-typed parameter is `CallI`. **Origin counting on
   local bindings stays** (`pkg/body/fn_scope.rs:29-34`): a value constructed
   or widened on the spot still binds its calls directly.
4. **The call site becomes the specialization site.** The inliner's refusal
   of a callee with an interface-typed parameter
   (`pkg/body/call/inline.rs:434-443`) is replaced: such a callee is
   inlinable on the same terms as any other (statement count, depth, not
   async), and each interface-typed parameter of the spliced body binds with
   the argument's origin — the argument's type when it is concrete, the
   argument binding's tracked origin when it is a path with one, untracked
   otherwise. That is the computation the call site used to do for
   `iface_origins`, applied to the spliced bindings; the lowering's
   devirtualization rule (D10) then binds the member directly, unchanged.
5. A helper too large to inline keeps its indirect calls. That is the one
   cost of this phase, and it is deliberate: a link-time pass could later
   clone such a body per call site, which is the same idea — the call site
   is the specialization site — applied at link.

**Task B — tests.** New `crates/rut-driver/tests/one_body.rs`:
`a_private_function_with_an_interface_parameter_compiles_once` (the program
carries one body for it, however many concrete types are passed),
`an_inlined_call_site_binds_the_member_directly` (the caller's body carries a
direct call for a concrete argument and a slot call for an unknown one),
`a_dead_private_function_with_an_interface_parameter_is_still_checked` (a
type error in it is a diagnostic although nothing calls it — today it is
not, because the body is skipped).

**Judge.** **The results do not move**: every test that runs a program —
`rut-driver`'s suites, the examples' suites, the VM's suites — passes with
the same output. Code-shape pins flip with declared deltas:
`compile_bytes.rs` for the fixtures that have such functions (fewer bodies),
and any pin that asserts a per-call-site variant. One tightening is
declared: a private function that widens an interface-typed parameter into
another interface now refuses, as an exported one already does
(`pkg/body/widen.rs:196`).

### Phase 6 — Local tables, keys, the Linker

**Law in this phase:** K1–K5, K9, K10, K13–K15, K18. Ids become local; the
Linker mints.

**Task A — a package owns its tables, and every row has a key.** Scope:
`pkg/**`, `typed/ir.rs`, `keyed/**` (new).

1. **`Keys`** (`pkg/state/keys.rs`), written at the three doors where a row
   enters or changes — `Types::intern_row`, `Types::push_row`,
   `Types::row_mut` (`pkg/state/mod.rs:508-532`). The site that makes a
   row names its key at the first two — `intern_row(row, key)`,
   `push_row(row, key)` — and `row_mut` patches a kind and changes no key.
   The key is spelled: a row of the fixed prefix → `Fixed`; a declared
   row → `Decl(DeclKey)`; an instantiation → `Decl(decl, its type arguments'
   keys)`; a shape → its kind over its children's keys; a generic
   parameter's row → `GenericParam(decl, name)`. A pushed row is keyed by
   what makes it the same row elsewhere (§Expected behaviour): an engine
   mint's, and the `Future<T>` frame view → `Engine(label, the answer types'
   keys)`; any other → `Own(pkg, index)`. `TypeExpr`
   becomes `TypeKey` and the `Recorder` records `types.key_of(ty)`.
2. `pipeline::compile(pkg, inputs, names)`: `Types::new()` moves inside it —
   the one site; `Build` absorbs `ProgramBuild` and `pkg/sink.rs` dies.
3. **`Types::place`** (§Expected behaviour). `pkg/bind.rs` binds from the
   dependencies' data by key: every lane of §Measured M5 reads `decls` and
   `types` instead of export rows. The import index hands a dependency
   module as its owner's `ModuleId`: `ImportTarget::Dep.module` is resolved
   once, in the graph, against the owner's tree (today it interns the
   segments, `graph/walk.rs:477-482`), so every lane compares
   `decl.key.module` as a `u32`. `module_ids`'s seventeen call sites,
   `ns_module_path` (`pkg/bind.rs:1181`) and `BoundDep.records`
   (`graph/inputs.rs:31`) die with the export rows.
4. `pkg/data.rs` replaces `pkg/exports.rs`'s read half: `snapshot` answers
   `PkgCompiledData`, at the end of the schedule (decision 4); a row whose
   key mentions a `GenericParam` is left out of it (decision 15). Each row
   it answers is `TypeEntry { key, kind, label }` — the row's `kind`, its
   `name` on a pushed row and `None` on every other (K18).
   `modules` is one `ModuleRow` per row of `pkg.modules`, its
   `module_path` the row's module path (`ModuleTree::module_path`,
   `module_tree.rs:190` — `ModuleTree::record` until Phase 8 lands).
   `ModuleExports` and the `Exported*` rows leave rut-ir.
5. `BoundDep` answers by key — `owner_of`, `template_of` — and
   `Lowerer::member` gains its placed-type arm (the owner's `decls`,
   through the row's key).
6. **The type row (K18)** — §Expected behaviour "The type row" is the
   recipe. `RutType.inst` and `types::Inst` leave
   `crates/rut-ir/src/types/kind.rs:128-136`; the `inst` arm leaves
   `RutType::for_each_type_id` (`crates/rut-ir/src/program/walk.rs:104-109`);
   `TypeTable::intern`'s scan dies
   (`crates/rut-ir/src/types/table.rs:103-110`). Each reader and writer in
   K18's table asks `key_of` or names the key instead. `keyed/label.rs`
   takes the seven label renders; `respell_self`'s struct row
   (`pkg/body/call/trait_static.rs:390-398`) becomes an `Own` row that
   carries its source's label.

**Task B — the Linker.** Scope: `link/**` (new), `graph/walk.rs`,
`graph/program.rs`, `graph/inputs.rs`,
`crates/rut-ir/src/program/{walk,finish,mod,exports}.rs`,
`crates/rut-ir/tests/{type_sites,surface_audit,types,id}.rs`.

1. `link/{mod,number,renumber,assemble}.rs` per §Expected behaviour. A
   program row is built at the first package that shows its key (K18): its
   `kind` is the package's stored `kind` with every local id mapped through
   that package's numbering — type ids and the `iface_id` of an interface
   object alike (`TyKind::map_ids`, new) — and its `name` is
   `key.label(deps)`; a descriptor likewise.
2. `Op::map_refs` (new, beside `map_type_ids`): `Call.func`,
   `MakeClosure.func`, `CallI.slot`, `Const.k`; a `ConstVal::TypeId` is
   renumbered before the union.
3. `graph/walk.rs`: collect → gate → compile in order → `Linker::link`; a
   node is `Collected` or `Compiled(PkgCompiledData)`.
4. `unsettled_id` → `unsettled_ref`: the walk's four new sites
   (§Measured M7); `type_sites.rs` re-pinned with a sentinel per kind —
   its `inst: Some` row (`:122-131`) goes with the field.
5. Tests: `compile_bytes.rs` re-pinned with declared deltas (a package's
   block is contiguous; duplicates are gone; ids follow key order); the
   order pins in `emit_instantiation.rs` flip to "the instantiation sits
   in each consumer's block", and its `row.inst` read (`:156-166`) asks the
   key; `crates/rut-driver/tests/keyed_link.rs`
   (acceptance 5) and `crates/rut-compiler/tests/keyed_law.rs`
   (acceptances 2–4 and 12).
6. Gates re-pinned: `capsule_gate.rs` (`CAPSULES`: −`graph/emit.rs Emitter`,
   −`pkg/sink.rs ProgramBuild`; +`link/mod.rs Linker`,
   +`pkg/state/keys.rs Keys`); `stage_tree_gate.rs` (`PKG_FILES`: −`sink.rs`,
   +`data.rs`, +`templates.rs`; `PKG_DIRS` gains `lower`; the top-level list
   gains `typed`, `keyed`, `link`); `public_face.rs:84-113` gains the new
   internal files; `word_gate.rs` un-retires `linker` and `link::` and
   retires `Emitter`, `TyEmitter`, `ask_ty`, `lend_program`, `InPkg`,
   `reserve_scratch`, `mint_member_stub`.
7. Prose: `docs/src/reference/compiler.md` (the pipeline, the stage table,
   "Monomorphization") and `compilation-model.md:59-74`; `AGENTS.md` laws 2,
   4, 5 and 7, the stage-capsule list, the package-pipeline law's seam
   sentence, the stage-tree inventory.

### Phase 7 — The PkgGraph is the manifests'

**Law in this phase:** K12. The other graph law — an import cycle between
files is refused — landed with the file-is-the-module law (G7) and needs no
work.

**Task — the PkgGraph is the manifests'.** Scope:
`crates/rut-compiler/src/graph/program.rs`, the collection half of
`graph/walk.rs`, `session/mod.rs`'s doc,
`docs/src/reference/compilation-model.md`.

1. `ProgramGraph::of_manifests` per §Expected behaviour; the
   import-site/site-less collection split dies; diagnostics C2 and C3.
2. `keyed_link.rs` gains `a_declared_but_unimported_dependency_compiles`;
   the tests that assert an unimported dependency's absence re-pin.
3. `compilation-model.md` reverses its import-driven paragraph: compilation
   is manifest-driven.

### Phase 8 — The module tree is keyed by its file (the bytes do not move)

**Law in this phase:** K11, and K15's spelling. A module is its file; the
file's path is the **module path**, and the stem is a name. The phase is
independent of Phases 1–7: it renames no key and moves no body.

**The old law.** `ModuleTree` keys a row by the stem of the module's file and
stores the stem: `Node { key, record, reexports }` and
`by_key: BTreeMap<Box<str>, ModuleId>`
(`crates/rut-compiler/src/module_tree.rs:33-42`, `:70-76`).
`add_row` computes the stem with `ModuleEdges::key_of` and lays or reuses a
row by it (`:122-140`); every lookup goes through the stem — `row_of_key`
(`:195-197`) and the two re-export walks (`:242-263`, `:271-279`). The same
stem is the module's NAME in everything source spells: a diagnostic's file
label (`session/files.rs:103`), a host row's registration string
(`host.rs:279`), a capability key (`pkg/scope.rs:493`), the `@/…` an import
suggestion spells (`pkg/scope/names.rs:72-74`). One rule did two jobs, and the
second made the first look necessary. It is not: the two spellings of one
name never share a package — the specifier refuses them (`mods/edges.rs:245`)
— so the file alone tells rows apart.

**The old word.** The landed code calls the file *record* and the stem a
*path*, in one struct side by side: the editor's `Stamp.record` is "the
file's path relative to its package's `src/` shell" and its `Stamp.mod_path`
is "the module key" (`crates/rut-lsp/src/world/mod.rs:99-104`);
`ModuleTree::record` hands back the file (`module_tree.rs:188-192`, pinned
by `tree.record(layout) == "layout.rut"`,
`crates/rut-compiler/tests/module_tree_builder.rs:30`) while
`fn module_path(scope, m)` hands back the stem's segments
(`pkg/exports.rs:998-1006`). The author's decision (§Locked decisions): the
file is the **module path**, spelled `module_path` in every structure that
carries it; *record* names no file; the stem is a *name*.

**The new law in one line.** *A module is its file: rows are keyed by the
module path, the stem is a name derived when source spells it, `add_row`
records the doubled spelling, and the module path is spelled `module_path`
wherever it is carried.*

```rust
// crates/rut-compiler/src/module_tree.rs
struct Node { module_path: Box<str>, reexports: BTreeMap<Box<str>, (Vis, ReexportTarget)> }
pub struct ModuleTree {
    nodes: Vec<Node>,
    by_module_path: BTreeMap<Box<str>, ModuleId>,   // the module path -> its row
    doubled: Vec<DoubledSpelling>,
}
/// two files whose module paths spell one module name (`x.rut` beside `x/index.rut`)
pub struct DoubledSpelling { pub name: Box<str>, pub first: ModuleId, pub second: ModuleId }
impl ModuleTreeBuilder {
    /// THE row door: lay `file`'s row, keyed by its module path; a file already laid answers its row
    pub fn add_row(&mut self, file: &str) -> ModuleId;
}
impl ModuleTree {
    /// the module path — the file the row was laid from (`record` before this phase)
    pub fn module_path(&self, id: ModuleId) -> &str;
    /// the module's NAME — `ModuleEdges::name_of` of its module path; derived, never stored
    pub fn name(&self, id: ModuleId) -> String;
    /// the name, split — the form a host row's registration string spells
    pub fn name_segments(&self, id: ModuleId) -> Vec<&str>;
    /// the row laid from `module_path`
    pub fn row_of_module_path(&self, module_path: &str) -> Option<ModuleId>;
    /// the row a specifier's stem names: the root for the empty stem, else
    /// `{stem}.rut` first, `{stem}/index.rut` second (`ModuleEdges::probes`)
    pub fn row_of_stem(&self, stem: &str) -> Option<ModuleId>;
    /// every doubled spelling the builder met, in lay order
    pub fn doubled(&self) -> &[DoubledSpelling];
}
// crates/rut-compiler/src/mods/mod.rs
pub struct ModuleSource { pub text: String, pub module_path: String }   // `file` before this phase
impl ModuleEdges { pub fn name_of(module_path: &str) -> String; }   // was `key_of`; the same five lines
```

`add_row` recognizes the doubled spelling as it lays: the builder alone
holds a name → first-row map, asks it for each file whose module path is
new, records `DoubledSpelling { name, first, second }` when another row
already owns the name, and drops the map at `build()`. The frozen tree never
looks a name up.

**No user-facing surface moves.** Every diagnostic text and file label,
every host registration string and all nine digests are byte-identical; the
judge is that only pins naming a door flip.

| caller | today | from this phase |
|---|---|---|
| the load (`session/load.rs:211`) | rows sorted by `key_of` of `ModuleSource.file` | sorted by `name_of` of `ModuleSource.module_path` — the same order, so no `ModuleId` moves |
| the load, once the tree is built (`:247`) | — | asserts `doubled()` is empty: the specifier already refused the pair, so a staged pair is a caller bug |
| an import site (`graph/program.rs:264`) | `modules.row_of_key(&stem)` | `modules.row_of_stem(&stem)` |
| a re-export walk (`module_tree.rs:244`, `:258`, `:277`) | `by_key.get(path.join("/"))` | `self.row_of_stem(&path.join("/"))` |
| a diagnostic, a host row, a capability key | `modules().key(m)`, `.segments(m)`, `files.key(m)` | `.name(m)`, `.name_segments(m)` |
| a module's file | `ModuleTree::record(m)` — 19 lines in 11 files under `crates/rut-compiler/src`, and `feature/hover/render.rs:294`, `:467` in the editor | `ModuleTree::module_path(m)` |
| the stem under a "path" word | `fn module_path(scope, m)` (`pkg/exports.rs:999`), `ns_module_path` (`pkg/bind.rs:1181`), `Stamp.mod_path` (`world/mod.rs:104`) | `fn name_segments(scope, m)`, `fn ns_name_segments`, `Stamp.module_name` |
| the editor | `tree.row_of_key(stem)`, `tree.key(id)`, a stamp's `mod_path` as the row → file door | `tree.row_of_stem(stem)`, `tree.name(id)`, the stamp's `module_path` as that door |

**Task A — the tree, the datum's spelling, and the compiler's readers.**
Scope: `crates/rut-compiler/src/{module_tree.rs, mods/**, session/load.rs,
session/files.rs, graph/**, host.rs, pkg/**}`,
`crates/rut-compiler/tests/{module_tree_builder,stage_tree_gate}.rs`,
`crates/rut-driver/{src/builtin.rs, src/pack/walk.rs, src/run/mount.rs,
tests/**}`, `crates/rut-wasm/src/lib.rs`, `crates/rut-cli/tests/**` — the
last three for the `ModuleSource` literals and the driver's spellers of the
datum (decision 19).

1. `module_tree.rs` per the shape above: `Node.record` and
   `ModuleTree::record` are `module_path`, `by_key` is `by_module_path`.
   `ReexportTarget` is unchanged: it carries the specifier's normalized stem
   (`session/load.rs:342-348`), a name source spells, and the tree resolves
   it at the walk.
2. `ModuleSource.file` is `module_path` (`mods/mod.rs:42`) at its 32 struct
   literals — 5 under `crates/*/src` (`mods/mod.rs:53`, `mods/edges.rs:365`,
   `rut-driver/src/builtin.rs:147`, `rut-wasm/src/lib.rs:486`, and the
   editor's `feature/check.rs:387`, which Task B renames) and 27 under
   `crates/*/tests` — and at its three reads (`session/load.rs:211`,
   `:213`, `:217`); its doc says *module path*.
3. `ModuleEdges::key_of` becomes `name_of` (`mods/mod.rs:142`), the same
   body, its doc "THE module path → name law". No other bare `key_of`
   remains under `crates/rut-compiler/src`; the plan's own `Types::key_of`
   (§Contracts) is a type row's key.
4. `session/files.rs:49`: `ModuleFile` keeps its cached field as `name` —
   it caches the diagnostic label (`:103`); `PkgFiles::key` becomes
   `PkgFiles::name` (`:73-76`).
5. The rename at the name sites under `graph/`, `host.rs`, `pkg/` and
   `session/` (§Ground truth 26). The `.record(` reads — 19 today, 18 once
   `graph/emit.rs` is gone (Phase 4) — become `.module_path(`. The stem's
   "path" words die: `fn module_path`
   (`pkg/exports.rs:999`) is `fn name_segments`, `ns_module_path`
   (`pkg/bind.rs:1181`) is `fn ns_name_segments`. `BoundDep.records`
   (`graph/inputs.rs:31`) is `BoundDep.module_paths`; it dies in Phase 6
   with the export rows.
6. `session/load.rs:211` sorts by `name_of`; the row assert's words
   (`:243`) say "name-ordered"; beside `builder.build()` (`:247`),
   `assert!(modules.doubled().is_empty(), ..)` names both module paths.
7. The driver's spellers of the datum say *module path*: `from_record`
   (`pack/walk.rs:477`, `run/mount.rs:39`), the closures' `record`
   (`pack/walk.rs:488`, `run/mount.rs:44`), and `builtin.rs:147-150`.
8. The comments that say *record* for a file say *module path*:
   `module_tree.rs`, `mods/mod.rs`, `mods/edges.rs`, `session/load.rs`,
   `session/mod.rs`, `session/files.rs`.
9. `stage_tree_gate.rs` (`:332`): `RETIRED_SPELLINGS` gains `row_of_key`
   and `mod_path`; `RETIRED_PHRASES` gains `.record(`.

**Task B — the editor.** Scope: `crates/rut-lsp/src/**`,
`crates/rut-lsp/tests/**`. It needs only Task A's door names, spelled above.

1. The eight `row_of_key` sites become `row_of_stem`:
   `feature/completion/paths.rs:382`, `feature/hover/render.rs:465`,
   `resolve/exports.rs:183`, `resolve/mods.rs:137`, `:173`,
   `resolve/scope.rs:277`, `:614`, `resolve/walk.rs:133`.
2. The row → file door matches the stamp's module path, not its name:
   `PkgTree::of` files each stamp through `row_of_module_path`
   (`resolve/mods.rs:129-142`), and `matches_mod` (`:45-56`, `find_mod`
   `:63`) compares `stamp.module_path` — the root's `index.rut` is also
   answered by the flat shape (no module path), as today. `label`
   (`:183-189`) reads `tree.name(id)`.
3. `own_records` (`resolve/mods.rs:378-413`) is `own_module_paths` and
   stops counting duplicates itself: the completion offer lists
   `tree.name(id)` over the tree's rows and flags the rows `doubled()` names
   (`feature/completion/specifier.rs:41` builds the tree from the `file` it
   already holds).
4. `Stamp.record` is `Stamp.module_path` and `Stamp.mod_path` is
   `Stamp.module_name` (`world/mod.rs:101`, `:104`) — the name, cached at
   the stamp (`Stamp.module` stays the package's manifest name) for the
   lanes that match diagnostic labels and spell specifiers
   (`feature/check.rs:97`, `feature/completion/auto_import.rs:102`); its
   constructor is `ModuleEdges::name_of` (`world/mod.rs:110`,
   `load/prelude.rs:76`).
5. The editor's other spellings of the datum follow: the constructors'
   parameter (`world/mod.rs:129`, `:143`), `check.rs`'s field (`:64`) and
   its `mod_path`, `doc_mod_path` (`:136`, `:153` — `module_name`,
   `doc_module_name`), `record_of` → `module_path_of`
   (`resolve/scope.rs:212`), `session.rs`'s `index_dep_at` parameter
   (`:188`), `load/dep_walk.rs:306`, `feature/hover/render.rs:294`,
   `:458-467`, `feature/completion/paths.rs:380`, the locals of
   `resolve/{mods,walk,exports}.rs`, and the one `ModuleSource` literal
   (`feature/check.rs:387`). The tests' names follow the vocabulary:
   `tests/deps.rs:638` is `module_name_stamps_spell_the_tree`, and
   `tests/common/mod.rs:948-952` binds `module_name`.

**Task C — the law's text.** Scope: `AGENTS.md`,
`docs/src/reference/modules-and-visibility.md`.

1. The node law (`:205-208`): a module is a FILE keyed by its module path;
   the stem of that path is its NAME (`ModuleEdges::name_of`), derived when
   source spells one and never a row's identity; `add_row` records the
   doubled spelling.
2. `:377` and `:577` sort by `name_of(module_path)`; `:385` names
   `ModuleEdges::name_of` the one module path → name law; `:399` adds that
   `add_row` records the doubled spelling beside the specifier's refusal.
3. The word: `:205`, `:293`, `:375` (`ModuleSource { text, module_path }`),
   `:385`, `:604` and `:935` say *module path* where they say *record* for a
   file.
   The other senses of *record* — the one-record law, a plain data struct —
   do not move.
4. The book's one sentence (`:76-78`) reads "A module's identity is its
   module path under `src/`"; its gates are `mdbook build docs` and
   `node scripts/deploy.cjs --book --dry-run`.

**Pins.**

- `crates/rut-compiler/tests/module_tree_builder.rs:11-17` becomes
  `name_is_the_one_module_path_to_name_law`: the same three values through
  `name_of`.
- `:20-35` becomes `added_rows_answer_by_module_path`: `name`, `module_path`
  and `name_segments` answer as today's `key`, `record` and `segments`, plus
  `row_of_stem("layout")`, `row_of_stem("layout/grid")` and
  `row_of_stem("")`.
- `:39-43` flips: `layout.rut` and `layout/index.rut` are two rows, each
  with its own module path; `doubled()` is `[{ name: "layout", first: a1,
  second: a2 }]`; `row_of_stem("layout")` answers `a1`, the file spelling
  first.
- `:147` reads `tree.name(ns)`; every walk's answer is unchanged.
- The 27 test literals `ModuleSource { text, file }` spell `module_path` (24
  in 20 files of `crates/rut-driver/tests/`,
  `crates/rut-compiler/tests/parsed_once.rs:24`, `identity_load.rs:15`,
  `crates/rut-cli/tests/member_values.rs:29`); no assertion moves.
- The names that spell the stem a path: `crates/rut-driver/tests/mods.rs:411`
  is `collection_gathers_every_file_with_its_module_name`, `:2122`
  `a_dep_module_name_without_a_namespace_is_refused`, `:2246`
  `qualified_static_call_through_the_module_name`, and `:495`'s message says
  "the refusal names the module path".
- Unchanged and still green: `crates/rut-cli/tests/own_package_uses.rs:227-254`
  (`pack`'s stray-file gate still names `src/imp.rut`),
  `crates/rut-driver/tests/specifiers.rs` (the doubled-spelling and the
  cycle texts), the nine `compile_bytes.rs` digests.

**Judge.** Every existing test passes; the nine digests and every diagnostic
text are unchanged; the two greps of acceptance 13 are empty.

**The closing act — this plan is removed.** The author's order: **after the
last phase, delete this plan.** Once Phase 8's gates are green and its
plan-alignment review has run, the same change — or the commit right after
it — deletes `keyed-package-law.md` from the repository root. From then on
the law's text lives in `AGENTS.md` (the keyed-package law, the typed-IR
and lowering rules, the stage-capsule list, the stage-tree inventory, the
module law's sentence) and the book (`docs/src/reference/compiler.md`,
`compilation-model.md`, the modules pages). The plan stays reachable in
history (`git show 7f56579d:keyed-package-law.md`); no second copy is kept
anywhere.

---

## Gates

At the end of every phase, from the repository root:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

Only the tests each phase touches — never the full workspace suite:

```sh
cargo nextest run -p rut-compiler                      # the gate suite is re-pinned by every phase
cargo nextest run -p rut-driver --test compile_bytes --test emit_instantiation --test final_id_falsifiers
cargo nextest run -p rut-driver --test typed_ir                                       # Phase 1
cargo nextest run -p rut-driver                        # Phase 2 and 3: every suite is the differential
cargo nextest run -p rut-driver --test templates                                      # Phase 4
cargo nextest run -p rut-driver --test one_body                                       # Phase 5 — the results do not move
cargo nextest run -p rut-driver --test keyed_link                                     # Phase 6
cargo nextest run -p rut-ir --test type_sites --test surface_audit --test types       # Phase 6
cargo nextest run -p rut-driver --test modules --test dep_dedup                     # Phase 7
cargo nextest run -p rut-compiler --test module_tree_builder --test stage_tree_gate # Phase 8
cargo nextest run -p rut-lsp                                                          # Phase 8
cargo nextest run -p rut-driver --test compile_bytes --test modules --test specifiers  # Phase 8
cargo nextest run -p rut-driver                                               # Phase 8: the ModuleSource literals touch 20 suites
cargo nextest run -p rut-cli --test own_package_uses --test member_values         # Phase 8
```

Phase 2 and Phase 3 additionally run the examples' suites and the book
blocks, because their judge is "every body compiles both ways equally":

```sh
cargo nextest run -p rut-cli --test book_blocks
cargo nextest run -p todolist -p sort -p digests -p plugin -p todolist-web -p rgh   # the examples
```

`mdbook build docs` after any book edit — Phase 8 rewrites one sentence of
`modules-and-visibility.md`, so it also runs `node scripts/deploy.cjs --book
--dry-run`, the book lane's own gate. No phase moves the lexer, the
parser, `rut-lsp-wasm` or the grammar, so the wasm release lane is not
triggered. Phase 8 edits `rut-lsp`'s core without moving a behaviour; the
shipped wasm is not refreshed.

---

## Out of scope

- **Parallel compilation.** K1 permits it — packages are independent
  functions over data — and nothing schedules it.
- **A compile cache, bytes on disk, or any encoding of `PkgCompiledData`.**
  The record is self-contained data (the author's decision); it is not
  written anywhere.
- **Tree shaking.** Bodies that nothing references ship, as dead private
  functions ship today. The Linker sees every reference, so a later pass can
  drop the unreachable ones (decision 17).
- **The import-cycle law.** The landed file-is-the-module law already
  refuses an import cycle between files (G7); this plan does not touch it.
  Phase 8 re-keys the module tree's rows and leaves that refusal as it
  landed.
- **Separate compilation.** A consumer still reads its dependency's
  declarations through data placed by key; a compiler in which a package
  compiles without its dependencies present is a later plan.
- **Lifting the sibling rule** (two modules may not each declare
  `function dup`). `DeclKey` carries the module, so the rule loses its
  mechanism — a language change, not this plan's.
- **Merging the two root bands into one.** The seam's read half moves; the
  bands keep their order so each package's body order does not move.
- **The optimizer.** `pkg/body/opt/**` moves to `pkg/lower/opt/` unchanged
  in Phase 2; its passes, their order and their budgets are not redesigned.
- **The VM's tables**, beyond the proof's new sites. `Program`'s shape is
  the contract; the machine boots it as-is.
- **`FuncCode.spans` and a per-function package tag.** No reader needs
  one (§Measured M12), so neither changes.
- **The other senses of *record*.** `PkgCompiledData` is *the record*
  (K15), and `struct` is the one-record law's record (`pkg/body/record.rs`,
  "a record literal"). Phase 8 moves only the word for a module's file.
- **Human acts.** Nothing is published, deployed or version-bumped; the
  std's surface does not move; the demo's wasm copy is not refreshed.

---

## Measured facts (read-only surveys, re-cited on `2e2a7317`)

Seven read-only survey passes read the compiler whole; their load-bearing
lines and counts are below, re-read on the landed tree (`2e2a7317`).

### M14 — the surface a new IR must cover

- Expressions the body compiler dispatches on — the 25 `ExprRef` variants
  (`crates/rut-ast/src/ast/expr/mod.rs`): Block Lit Path Self Call Method
  Field Index Assert Unary Binary Assign Lambda FStr Record Tuple ArrayLit
  ArrayRepeat WhenExpr If Await AsyncBlock Typeid Cast Error.
- Statements — the 11 arms of `compile_stmt`
  (`crates/rut-compiler/src/pkg/body/stmt.rs`): Let If While ForOf ForC
  Return When Break Continue Expr Error.
- Size of `pkg/body/`: 23,879 lines — top level 11,680, `call/` 6,624,
  `asyncfn/` 3,230, `opt/` 1,770, `intrinsic/` 575; 57 files.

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
`call/trait_static.rs:495`, `call/foreign_struct.rs:358`).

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
(`body/intrinsic/api.rs:135-149`).

**The closed set.** `in` = the type facts needed; `out` = what is picked.

| # | decision | in | out | sites |
|---|---|---|---|---|
| D1 | move kind | `repr_of(T)` | `Mov` ∣ `MovRef` | `body/code.rs:226` ← `block.rs:85,161,210,233,324,386,409,423`, `fn_scope.rs:390,421`, `when.rs:107,138`, `stmt.rs:295`, `call/inline.rs:515` |
| D2 | field-slot repr | `repr_of(field ty)` | `GetF/SetF.repr` | `body/tyenv.rs:312`, `assign.rs:116,620,632,655`, `call/field.rs:59`, `path.rs:295`, `block.rs:519`, `loop.rs:394`, `fn_scope.rs:383,410`, `asyncfn/block.rs:323` |
| D3 | element repr | `elem_of(elem)` | `ArrGet/ArrSet.repr` | `body/slice.rs:145,217`, `lit.rs:149` |
| D4 | `==` law | `eq_law_of` | `EqI` ∣ `EqF` ∣ `StrCmp` ∣ `ArrayCmp` ∣ `RefEq` ∣ `OptCmp` ∣ chain | `body/ops.rs:25-32`, `:263-317`, `when.rs:419-421` |
| D5 | numeric family, width, signedness | `Prim(p)` | the `*I`/`*F` families, `Conv`, const bits, **the branch layout of checked/saturating expansions**, the float `Nat` | `body/ops.rs:321-422`, `assign.rs:675-754`, `expr.rs:459-471`, `:514-546`, `intrinsic.rs:83-478`, `call/builtin.rs:518-572` |
| D6 | literal typing | the expected type | register type, `ConstRaw.bits` | `body/lit.rs:220-313` |
| D7 | type-id operands | the substituted type, maybe a fresh row | `ty:` on the 13 carriers, `ConstVal::TypeId`, capture-cell rows | `body/expr.rs:58,254,315`, `code.rs:206`, `lit.rs:71,119`, `record.rs:203,374,426`, `assign.rs:438,499`, `call/builtin.rs:71,195`, `call/static.rs:248`, `loop.rs:272,330`, `intrinsic.rs:467`, `call/path.rs:378,423`, `call/foreign.rs:210`, `fn_scope.rs:272,355`, `capture.rs:125`, `intrinsic/api.rs:178,258`, `asyncfn/block.rs:315` |
| D8 | call target | the concrete receiver and args | the callee's key: a member instantiation, a generic per args, a lambda per enclosing substitution, an engine mint per answer type | `call/placeholder.rs:76,178,219`, `call/trait_static.rs:83,196,495`, `member.rs:64,78`, `call/method.rs:357`, `call/free.rs:303`, `call/inline.rs:347`, `call/static.rs:640,810`, `call/foreign_generic.rs:196`, `call/foreign_struct.rs:358`, `closure.rs:126`, `call/foreign.rs:112,135`, `intrinsic/api.rs:139` |
| D9 | dispatch form by receiver kind | `kind(T)`, intrinsic, carried, instantiated | intrinsic inline ∣ builtin `CallNat` ∣ sequence ∣ inherent `Call` ∣ `CallI` ∣ `CallFn` ∣ refuse | `call/method.rs:49-142`, `call/dispatch.rs:35,69`, `call/builtin.rs:108-116`, `slice.rs:49-65`, `expr.rs:355,398`, `loop.rs:266,286`, `intrinsic.rs:115` |
| D10 | devirtualization | a binding's single origin and the member on it | direct `Call` ∣ `CallI` | `call/trait_static.rs:596-702`; origins at `stmt.rs:121-136`, `assign.rs:243-250`, `call/free.rs:257-270` |
| D11 | emit or not on a head | `kind(T)` | an op ∣ nothing | `call/field.rs:32`, `path.rs:248`, `assign.rs:73,124,314,537`, `expr.rs:346,440,509`, `call/dispatch.rs:27,61`, `tyenv.rs:327`, `ops.rs:330,366,399`, `assign.rs:730`, `when.rs:397`, `loop.rs:373`, `fstr.rs:143` |
| D12 | compile-time folds on type identity | the substituted types | `ConstRaw` and a pruned arm ∣ a runtime compare | `ops.rs:246-262`, `call/path.rs:17-49`, `call/qualified.rs:263`; consumed `block.rs:125,275`, `stmt.rs:230` |
| D13 | capture promotion | `is_ref(ty)` ∩ the captured ∩ the assigned sets | a cell-backed binding ∣ a plain register | `capture.rs:103-108`, `fn_scope.rs:264-307`, `:346-365`, `closure.rs:74-101` |
| D14 | merge shape | whether the arm types agree | the merge move ∣ none | `block.rs:209`, `:385` |
| D15 | loop family | `slice_info` ∣ `Map` | map ∣ str ∣ bytes ∣ array loop | `loop.rs:266-370` |
| D16 | inlining | callee kinds, flags, size, "compiles clean" | a spliced body ∣ `Call` | `call/inline.rs:431-455` (methods are off, `:382-408`) |
| D17 | optimizer rewrites | op variants, baked reprs, the disposal set | elide ∣ fuse ∣ `OptValue→OptRaw` ∣ SROA | `opt/peephole.rs:111`, `opt/copy_fwd.rs:58`, `opt/fuse.rs:72-94`, `opt/prim.rs:79-171`, `opt/sroa.rs:146,171,373,486` |
| D18 | async-block frame | the captured locals' substituted types | frame fields, park-spill, release | `asyncfn/block.rs:161`, `:315-351`, `asyncfn/weave.rs:675-706`, `:735-775`, `:849-858` |
| D19 | releases | `is_ref` of every register type | derived by `Program::finish` — `regs` must be substituted first | `crates/rut-ir/src/program/finish.rs:18-55` |
| D20 | verdicts to re-run | the concrete types | equal-width, formattable, when-exhaustive, arm agreement, for-of destructure, map key, union capability, intrinsic literal ban, bound admission | `ops.rs:213`, `fstr.rs:178`, `when.rs:236`, `block.rs:191,366`, `loop.rs:128`, `call/static.rs:196`, `call/field.rs:209`, `record.rs:59`, `widen.rs:64,152`, `call/free.rs:196` |

**Counts.** 128 rows in the survey's table — a row is one site or a group
of sites: 97 DEFERRED (a bare head 35, a call target or origin 15, a nested
operand 12, a type-id operand 10, a structural change 10, a fold 8, a verdict
7), 14 template-time (field indices, `Fn`-typed calls, interface slots under
a bound, the for-of loop var), 12 with no parameter reachable (async
functions and methods, host rows, codec, str/bytes members), and 5 mechanics
rows (the optimizer's passes and the placeholder facts).

**Settled by reading (`2e2a7317`):** a generic `async function` cannot reach the
template roots: `roots::templates`' free loop has no `is_async` filter
(`pkg/roots.rs:220-233`; its method loop does, `:237`), but the declaration
is refused first (`pkg/declare/collect.rs:259-264`) and the first
`stop_on_diags` (`pkg/pipeline.rs:141`) stops the package before
`generic_check::check` — the only caller of `templates`
(`pkg/generic_check.rs:164`, `pkg/pipeline.rs:161`). An `async { }` block in
a generic body is not refused: captures enter as frame fields under their
already-substituted types and the `Inst` is keyed by the enclosing
substitution (`asyncfn/block.rs:159-162`, `:170-174`), but the frame body
weaves under an EMPTY `TyEnv` substitution and no bounds
(`asyncfn/weave.rs:490-502`) — a lambda re-arms its recorded one
(`body/compile.rs:484-495`) — so a type spelled with the parameter inside
the block falls to `unknown type` (`pkg/state/types.rs:686`, `:1037`). A
type argument MAY be `?T`, `nil` or an interface object: no lane refuses the
kind — the spelled lane checks arity, then resolves each argument
(`pkg/state/types.rs:810-829`); `instantiate_local` runs only bound and
map-key admission (`pkg/resolve/inst.rs:362-469`); `unify_generic_val` binds
a bare parameter to whatever the argument is (`body/generic.rs:173-196`).

### M2 — where a type row enters, and how it is keyed

- Two doors append rows and they are the compiler's only callers of the
  table's: `Types::intern_row` (dedups on `(name.id, inst, kind)`,
  `crates/rut-ir/src/types/table.rs:103-110`) and `Types::push_row` (never,
  `:116-119`), both at `pkg/state/mod.rs:518-532`. A third door patches in
  place and bypasses both: `Types::row_mut` (`pkg/state/mod.rs:508-510`).
  **A key is recorded at exactly these three doors.**
- `intern_row` sites: `pkg/state/composing.rs:112,129,149,159,186,215`
  (`[T]`, map, fn type, interface object, non-crossing `?T`, tuple);
  `pkg/resolve/inst.rs:327` (the check's scratch instantiation), `:394`
  (a generic instantiation, `{ name: "X<..>", inst: Some { base, args },
  Struct { fields: [] } }`, fields patched at `:458`);
  `pkg/declare/collect.rs:480` (a declared enum, whole), `:526` (a declared
  struct, an EMPTY placeholder, fields patched at `:629` for the generic
  template and `:675` for a plain one);
  `pkg/body/call/trait_static.rs:394` (`respell_self`, keeps name and inst).
- `push_row` sites — all package-private rows: the `Param` row
  (`pkg/state/types.rs:76`, memo `param_rows`); the await shell
  (`pkg/resolve/ty.rs:185`, memo `future_frames`); async frames and
  checkpoint enums (`asyncfn/start.rs:149,171`, `asyncfn/mint.rs:399,434`,
  `asyncfn/engine.rs:34,58,466,481`, `asyncfn/host.rs:127`); capture cells
  (`body/capture.rs:125`, no memo, a per-capsule counter).
- A crossing `?T` mints no row: it answers a boot row through `opt_row`
  (`crates/rut-ir/src/types/boot.rs:151-161`).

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

- The three asks — `pkg/resolve/inst.rs:216` (a foreign generic), `:264`
  (`instantiate_foreign_template`, a foreign template in hand) and
  `pkg/resolve/ty.rs:217` (`Future<T>`) — reach `Emitter::instantiate`
  (`graph/emit.rs:72-134`), which runs `instantiate_local`
  (`pkg/resolve/inst.rs:362-469`) in the owner's parked scope. That reads:
  `scope.find_data`, the declaration's file, `decl.ty` as `inst.base`,
  `decl.generics`, `decl.impls` substituted then `record_impl`,
  `decl.requires` → `admit_bounds` (`:424`), and the AST's field list — each
  field's type re-resolved plus its name, visibility, const and static flags
  (`:425-453`) — and the hidden field for an intrinsic linkage (`:454`).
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
  answers is already routed (`routed`, `pkg/state/mod.rs:495-497`) — a
  memo hit (`graph/emit.rs:93-95`) or the row `instantiate_local` just
  laid, where the memo's only writer `record_inst` sits beside
  `record_inst_data` (`pkg/resolve/inst.rs:402-403`) — while the owner's
  `admit = false` run (`graph/emit.rs:117`) skips its own
  `check_map_field_keys` (`pkg/resolve/inst.rs:461-467`) and marks nothing.

### M5 — what binding reads, and how types cross today

- Nothing is carried or re-spelled: `LinkedDep::ty_of` returns the row id
  verbatim (`pkg/bind.rs:154-156`); the "the link rebases it" comments are
  stale (`pkg/state/types.rs:947-949`, `:984-985`).
- Lanes and the fields each reads: interfaces (`:226-284`: name id,
  descriptor id, generics), functions (`:329-442`: every `ExportedFn`
  field), generic functions (`:448-512`: every field), constants
  (`:525-552`), types (`:556-712`: name id, module, row, impls, is_generic,
  params, owner, gated, linkage — plus two reads of the shared table for
  enum members and interface ids), inherents (`:723-760`), dep modules
  (`:773-1216`).
- The binding rows (`pkg/scope/foreigns.rs`): `ForeignFn { name, func: u32,
  params, ret, is_async, host, type_params, is_intrinsic }` (`:470-486`),
  `ForeignGenericFn { name, owner, params, args, ret }` (`:555-562`),
  `ForeignGeneric { owner, params, template: TypeId }` (`:455-465`),
  `ForeignIface { id: u32, generics }` (`:529-533`), `ForeignInherent {
  target: TypeId, methods: Vec<ExportedMethod>, is_intrinsic }`
  (`:542-551`), `DepMod` (`:493-522`).

### M6 — interfaces, slots, and the dispatch rows

- A descriptor enters through `push_iface` (id = `ifaces.len()`,
  `pkg/state/mod.rs:332-336`) from five sites: a declared non-generic
  interface (`pkg/declare/collect.rs:754`, filled at `:866`), a local
  generic instantiation (`pkg/resolve/inst.rs:113`), a substituted one
  (`:590`), a foreign one (`pkg/resolve/ty.rs:78`), and the engine's
  `Future<elem>` (`ty.rs:146`). Keys: `iface_inst` on `(base descriptor id,
  args)` (`state/mod.rs:66`), with the reserved bases `IFACE_DECL_BASE` and
  `FUTURE_BASE` (`:52-53`).
- **A slot is a position in the final table** — a running sum of method
  counts (`iface_slot`, `pkg/state/types.rs:1465-1476`) — baked at body
  compile time into `Op::CallI { slot }` (`call/trait_static.rs:570`,
  `asyncfn/await.rs:143`) and the fills (`pkg/mono.rs:211`,
  `asyncfn/mint.rs:447-453`, `asyncfn/engine.rs:76-78,512-515`,
  `asyncfn/host.rs:136-138`). It is correct for an early package only
  because the one descriptor table is append-only and method counts are
  fixed before any body compiles; nothing asserts that.
- Dispatch rows: `record_impl` (`state/mod.rs:471-486`), `fill_vtable`
  (`:551-561`; written at `pkg/mono.rs:280,293`), `set_disposal`
  (`:565-571`; `pkg/mono.rs:322`), `set_yield_slots` (`:597-599`; from the
  mint's drain at `graph/emit.rs:599`), and the mint registry's records
  (`asyncfn/mint.rs:321-373`, `:446-456`).

### M7 — how the program is assembled, and what the VM relies on

- `Emitter::finish` (`graph/emit.rs:572-694`), in order: grow every
  vtable row to the total slot count (`:590-591`); sort and dedup the
  declared pairs (`:594`); drain the mint registry into async rows and
  yield rows (`:597-599`); derive the slot table (`:600`); move the tables
  out (`:602`); build `Program` (`:603-622`); the declared-fill check
  (`:629-672`); `unsettled_id` (`:677`); `Program::finish()` (`:689`).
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
  distinguished only by field name: `func`, `slot`, `k`, `argv_off`,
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
- 289 `emit(` sites in 41 files.

### M10 — the sink, and how a call gets its target

- A body's id: `ensure_inst` (`pkg/mono.rs:21-64`) reserves a slot, queues
  the body, and writes the body index for a declared body. `drain`
  (`:113-153`) compiles the queue.
- A local call: `ensure_inst(FnKey::Free | Method)` → `Op::Call { func }`
  (`call/free.rs:298-319`, `call/trait_static.rs:190-214`).
- A foreign call: `ForeignFn.func`, read straight into `Op::Call`
  (`call/foreign.rs:238-246`, `call/qualified.rs:402-410`) or
  `MakeClosure` (`body/fn_value.rs:515`; a local host row's function value at
  `:415`). A second `ForeignFn { func: f.fid }` is built at
  `pkg/bind.rs:938-947`.
- A generic callee: a placeholder argument → `reserve_scratch`; otherwise
  the ask (`call/foreign_generic.rs:189-222`,
  `call/foreign_struct.rs:341-374`).
- An interface call: the slot from `iface_slot` → `Op::CallI`
  (`call/trait_static.rs:569-577`).

### M11 — lambdas, the compiler, substitution

- **Lambdas are legal inside generic functions** and compile once per
  enclosing substitution: `Inst { key: FnKey::Lambda, subst: env.subst() }`
  (`body/closure.rs:115-145`; `pkg/sink.rs:41-56`). The doc at
  `pkg/state/mono.rs:15-16` saying otherwise is stale.
- `FnCompiler` (`body/mod.rs:62-109`): twelve fields; `compile` sets the
  substitution into `TyEnv` (`body/compile.rs:277-312`) and finishes through
  `Code::finish` (`:451`).
- Substitution is by name: `resolve_leaf` looks the environment up by name
  id and falls to the declaration's `#<name>` row (`pkg/state/types.rs:685-689`).

### M12 — spans, host thunks, stubs

- `spans` has one writer (`pkg/body/code.rs:244-246`) and one reader, the
  package's own `finish`, which turns each into a line and column
  (`:391-404`). The VM reads only `pos` (`crates/rut-vm/src/engine/trace.rs:96-102`).
  **No reader needs a function's package.**
- A declared host row's thunk is keyed by its registration string and
  referenced across packages through `ExportedFn.fid` → `ForeignFn.func`
  (`host.rs:367-389`, `pkg/bind.rs:1031-1040`). Host-async families,
  engine yield pairs and `__select*` are minted at the consumer's call
  (`asyncfn/host.rs:79-214`, `asyncfn/engine.rs:84-247`,
  `call/foreign.rs:59-70`). A start wrapper is appended by its exporter
  (`asyncfn/start.rs:58-115`). Intrinsic stubs are engine-only
  (`body/compile.rs:139-185`).

### M13 — pins that move with any of the directions

`compile_bytes.rs` (nine digests); `emit_instantiation.rs:183,212,262,380,428`
(order); `final_id_falsifiers.rs:125,177,222`;
`param_trait_impls.rs:215-232`; `std_cdn_laws.rs:275`;
`source_pack.rs:186`; `intent_api.rs:60,113`; `crates/rut-ir/tests/type_sites.rs`;
`crates/rut-compiler/tests/parsed_once.rs:369-408` (per-package `spans.1`).

### M15 — a type row's name and `inst`: who writes them, who reads them

- **After the link**, three rows are found by `name.id` and fifteen sites
  read a label through `Program::type_name` (fourteen messages, the reflect
  door); nothing reads an `inst` (§Ground truth 27).
- **Inside a compile**, `inst` has two writers and eleven readers, and a
  crossable row's label is rendered at seven sites. The table's doors have
  23 callers — `intern_row` at `pkg/state/composing.rs:112`, `:129`,
  `:149`, `:159`, `:186`, `:215`, `pkg/body/call/trait_static.rs:394`,
  `pkg/resolve/inst.rs:327`, `:394`, `pkg/declare/collect.rs:480`, `:526`;
  `push_row` at `pkg/state/types.rs:76`, `asyncfn/engine.rs:34`, `:58`,
  `:466`, `:481`, `asyncfn/mint.rs:399`, `:434`, `asyncfn/host.rs:127`,
  `asyncfn/start.rs:149`, `:171`, `body/capture.rs:125`,
  `pkg/resolve/ty.rs:185`.
- **The one row-making site that is no declaration's**: `respell_self`
  (`pkg/body/call/trait_static.rs:329-398`) rewrites a struct's fields
  under `Self := concrete` for a devirtualized call and gives the result
  its source's `name` and `inst` (`:390-398`) — a second row with the
  first one's name and `inst`, told apart only by its `kind`.

---

## Pre-flight audit

1. **A stated law?** K1–K18; every edit below is derived from one.
2. **Symptom-only edits?** None. The typed IR exists because K6 and K7
   demand it; lowering because K8; `place` and `member` because K9; the
   module tree's re-keying because K11; the key-and-kind row because K18;
   and the module path's one spelling because K15.
3. **What dies?** K17, beside what replaces it.
4. **Fresh restart?** Written from scratch for "packages compile alone",
   this is the shape: typecheck once to typed IR, lower where the types are
   concrete, keys for identity, one minter.
5. **Kept for compatibility?** Nothing; `ModuleExports` dies with its last
   reader, no mirrored op enum is built (decision 14), and no row carries
   a name or an `inst` its key already spells (K18).
6. **Facts cited?** §Ground truth and §Measured facts, read this session;
   re-read on the landed tree (`2e2a7317`).
7. **Current situation with folded code?** §Current situation 1–3 and 6;
   §Measured facts M1–M15 with their sites; Phase 8's old law and shape.
8. **Expected behaviour and the walkthrough?** §Expected behaviour, from
   the example's source to the finished program, in the landed grammar.
9. **Disjoint parallel tasks?** Phase 8's three tasks are parallel with
   disjoint scopes (`rut-compiler` and the `ModuleSource` literal sites,
   `rut-lsp`, `AGENTS.md` and the book); its Task B needs only Task A's door
   names, spelled in the phase. In every other phase, where a phase lists
   Task A and Task B, B consumes A's output and follows it.
10. **Every phase green?** §Gates per phase, and "the bytes do not move" is
    the judge of the four phases that split the compiler.
11. **A stranger could implement it?** The split is a large mechanical move
    with a recipe (the wrapping rule, the move-not-a-copy rule, the order
    of work) and a differential judge on every body; M1 names the lines to
    move and the decision each makes.
12. **Out of scope explicit?** Yes, including the human acts.
