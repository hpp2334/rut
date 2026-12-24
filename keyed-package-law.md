# The keyed-package law — a package compiles alone into keyed IR (local ids over keys), the Linker alone mints program ids, and generics cross as templates

A proposal. At plan time `main` is `0ab879b3` (tree clean). **The base is
`main` plus the file-is-the-module law landed** — the branch
`origin/batch-plan-impl/the-file-is-the-module` (tip `7d4c6c5a`, based on
`4e9645d9`; it does not yet contain `0ab879b3`). Every line number for the
compiler's internals is at `0ab879b3`, read this session — directly, or
through three read-only survey passes; entries marked *(survey)* were read
by a pass and are re-read by Phase 0 before any code moves. Every name of
the import vocabulary is the landed spelling, cited from the landing plan
(`~/.opencode/plan/the-file-is-the-module.md`, cited `fim:LINE`) or the
branch tip (cited `@fim`). Nothing was committed or branched for this plan.

**This plan removes itself.** The author's order: after its last phase, the
plan file is deleted (see "The closing act" at the end of Phase 4).

**Locked decisions** (the author's, answered this session):

| question | decision |
|---|---|
| where a dependency's generic body compiles | in **every consumer that meets it**; the consumer records it under `instantiations`; the Linker keeps one body per key |
| how the consumer gets the body | **a new IR**: the owner's data carries the generic as a template; the link phase reads **no source and no AST** |
| what the new IR covers | **all of `PkgCompiledData`**, not only generics; the Linker translates it into the VM's IR |
| ids inside `PkgCompiledData` | **local ids**, each referencing a **key stored once** in a table (fast compares, small data) |
| file import cycles | **rejected** (reverses the landing plan's law L5) |
| what "serializable" means | **self-contained data**; interned names may stay session-global `IdentId`s |
| PkgGraph edges | **manifest-driven**: every `deps` row is an edge, every declared dependency is a node |

---

## Goal

**The itch.** A package compile is not a function of its inputs. Today it
is a re-entrant walk over state the package does not own:

- it borrows the walk's ONE type table and ONE code sink
  (`pkg/pipeline.rs:49-59` — `types: &mut Types, program: &mut ProgramBuild`,
  and `Build::over(pkg, program)`), so every id it mints is a **program**
  id at the moment of its mint;
- when one of its bodies meets a dependency's generic, it **suspends
  itself**, takes the dependency's compiled node out of the graph — the
  node that parks the dependency's whole live name world — and compiles the
  dependency's body in between its own halves
  (`graph/emit.rs:129-142`, `:260-390`);
- so two compiles are alive at once, which is why the interner is a
  parameter of every door that interns (`pkg/state/mod.rs:214-220`), why
  `Build::lend_program` re-lends the sink (`pkg/build.rs:82-83`), why a
  `PkgScope` is parked on a graph node (`graph/program.rs:39-43`), and why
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

**The new law in one line.** *A package compiles alone into keyed IR — local
ids over keys — and the Linker alone mints program ids.*

---

## Current situation

### 1. The walk owns one table and one sink

```rust
// graph/walk.rs:60-68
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

`Types::new()` and `ProgramBuild::new()` have exactly one production call
site each — these two lines. `pipeline::compile` takes all three handles:

```rust
// pkg/pipeline.rs:49-59
pub(crate) fn compile<'a>(pkg: &'a Pkg, names: &mut Interner, inputs: CompileInputs,
    emit: &mut Emitter<'a>, types: &mut Types, program: &mut ProgramBuild) -> ProgramOutput<'a> {
    let mut pkg_scope = PkgScope::new(pkg, uses);
    let mut build = Build::over(pkg, program);
```

`Build` is a forwarder: its `program: &'r mut ProgramBuild` field
(`pkg/build.rs:51`) and every code-side door forwards to it
(`place`, `append`, `konst`, `reserve`, `fid_of`, `index_body` …,
`pkg/build.rs:194-315`).

### 2. The ask: a consumer re-enters its dependency

```rust
// graph/emit.rs:136-141
let Some((idx, mut node)) = self.graph.take_compiled(&inst.owner) else { return Err(()) };
let result = self.compile_body(names, types, build, inst, &mut node);
self.graph.put_compiled(idx, node);
result
```

`compile_body_inner` then builds the emission's own handle over the
**consumer's** sink (`Build::over(node.pkg, build.lend_program())`,
`graph/emit.rs:273`), runs the dependency's body in the dependency's parked
scope (`bodies::run(scope, names, self, types, &mut eb, roots)`, `:371`),
and appends the diagnostics to the **Emitter's** list (`:372-376`).

The sites that ask:

| ask | sites |
|---|---|
| a body | `pkg/body/call/foreign_generic.rs:205`, `call/foreign_struct.rs:373`, `call/trait_static.rs:452-453` and `:504`, `pkg/body/member.rs:78-81` (which turns `Err` into `u32::MAX` and records nothing), `pkg/mono.rs:259` |
| a type row | `pkg/resolve/inst.rs:216`, `pkg/resolve/ty.rs:217`, through `TyEmitter::ask_ty` (`pkg/state/mod.rs:151-161`) |

`Emitter` is threaded as `emit: &mut Emitter` through every stage — the
survey counts 11 `use crate::graph::Emitter;` lines under `pkg/`, ~50
`emit:` parameters outside `pkg/body/`, ~45 inside it, and 22 `dyn TyEmitter`
parameters. `FnCompiler`'s third field is `emit` (pinned:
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

`ModuleExports` (`crates/rut-ir/src/program/exports.rs:222-240`, *survey*)
has six vectors, and every row carries **program** ids: `ExportedFn { fid:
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
| iface id | `TyKind::IfaceObj.iface_id` (`types/kind.rs:92-98`), `type_impls.1`, `iface_slots.0` | **no** |
| slot | `Op::CallI.slot` (`ops/op.rs:289-298`), `yield_slot` | **no** |

(*survey*; `program/walk.rs:277-347` visits `TypeId`s only — no
`for_each_fid` exists in `rut-ir`.) Boot rows are fixed: `BOOT_LEN = 30`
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

How many op choices read a type (at `0ab879b3`, under `pkg/`):
`repr_of(` 34, `is_ref(` 15, `arith(` 14, `cmpop(` 8, `bitop(` 5,
`elem_of(` 5, `wrap_arith(` 2, `law_of(` 2, `eq_law_of(` 2; `TyKind::`
appears 148 times under `pkg/body` (IfaceObj 26, Struct 19, Prim 18,
AsyncFrame 16, Opt 14, Enum 12, Array 10, Map 8, Fn 8). Not every one is an
emission site — separating them is Phase 0's deliverable.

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

### The two phases

```text
Compiler::compile(root):
  graph = PkgGraph::of_manifests(root)          every deps row an edge; a cycle is a diagnostic
  gate(graph)                                   every parse panel + every unresolved import, at once
  for node in graph, topological order:         dependencies first
      data[node] = pkg::compile(node.pkg, world = the data compiled so far, names)
  Program = Linker::link(graph, data, root)     the ONLY place an id is minted
```

`pkg::compile` is a function: source in, the dependencies' data in, one
`PkgCompiledData` out. It borrows no other package's scope, AST, table or
sink, and no second compile is ever alive.

### Keys — a package's program-wide identity

```rust
pub(crate) struct DeclKey { pub pkg: Spec, pub module: ModuleId, pub decl: DeclId }
pub(crate) struct DeclId(pub u32);          // the declaration node's slot index in its module's arena

pub(crate) enum TypeKey {
    Boot(TypeId),                                    // a boot row; its id is fixed in every table
    Decl { decl: DeclKey, args: Vec<TypeKey> },      // a declared struct/enum, instantiated
    Iface { decl: DeclKey, args: Vec<TypeKey> },     // an interface descriptor
    Array(Box<TypeKey>), Opt(Box<TypeKey>), Map(Box<TypeKey>, Box<TypeKey>),
    Tuple(Vec<TypeKey>), Fn { params: Vec<TypeKey>, ret: Box<TypeKey> },
    Param { decl: DeclKey, param: IdentId },         // a generic parameter's own row — inside its declaration only
}
pub(crate) struct BodyKey { pub decl: DeclKey, pub args: Vec<TypeKey>, pub origins: Vec<TypeKey> }
```

`DeclKey` is the triple `InPkg<T>` already carries (`filed.rs:52-58`),
`BodyKey` is `InstKey` (`pkg/state/mono.rs:63-67`) with keys for ids. The
author's `(Spec, ModuleId, …)` is `DeclKey`; a type's key is that, plus its
arguments.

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

### The record

```rust
pub(crate) struct PkgCompiledData {
    pub spec: Spec,
    pub modules: Vec<ModuleRow>,              // ModuleId -> { key: the key path, record }
    pub decls: Vec<DeclEntry>,                // LocalDecl -> kind, name, vis, signature, generics, impls — PUBLIC AND PRIVATE
    pub types: Vec<TypeEntry>,                // LocalTy  -> what the id denotes: Boot | Key(TypeKey) | Own(the row verbatim)
    pub ifaces: Vec<IfaceEntry>,              // LocalIface -> key + methods (signatures in LocalTy)
    pub bodies: Vec<BodyEntry>,               // LocalFn  -> Defined(KFunc) | Extern(BodyKey)
    pub instantiations: Vec<Instantiation>,   // the bodies this package SPECIALIZED from a dependency's template
    pub templates: Vec<Template>,             // the generics this package EXPORTS
    pub consts: Vec<ConstVal>,
    pub offers: Vec<(Name, LocalFn)>,
    pub type_impls: Vec<(LocalTy, LocalIface)>,
    pub dispatch: DispatchRows,               // vtable rows, disposal, yield slots, async rows — keyed
    pub host_rows: Vec<HostRowRecord>,
}

/// the author's shape: a generic's key and its arguments' keys, each referenced by local id
pub(crate) struct Instantiation { pub generic: LocalDecl, pub arguments: Vec<LocalTy>, pub body: LocalFn }
```

A type's **structure** is not copied between packages: it lives with the
declaration that owns it (`decls`, for a `Decl`/`Iface` key), in the key
itself (a shape), or verbatim in the one package that minted it (`Own`: a
capture cell, an async frame, a checkpoint enum — rows that never cross).

### The keyed ops

`KOp` is the VM's `Op` with its id operands re-spelled, plus a closed set of
**deferred** ops that appear only inside a `Template`:

| VM operand | keyed spelling |
|---|---|
| a `TypeId` (the 13 carriers) | `LocalTy` |
| `Call.func`, `MakeClosure.func` | `LocalFn` |
| `CallI.slot` | `{ iface: LocalIface, method: u16 }` |
| `Const.k` | a local const index |
| everything else (`Reg`, `Label`, `Nat`, field and member indices, `Repr`/`PrimTy`/`OptLaw`) | unchanged |

`lower_op: fn(&KOp, &Numbering) -> Op` is total — no wildcard arm — so a new
`KOp` cannot ship without its lowering rule.

### Templates — how a generic crosses

**A template is the generic's body compiled once, by its owner, against its
own parameter rows, with every op whose choice reads a type that mentions a
parameter left deferred.**

The mechanism is one layer. Every place the body compiler picks an op *by a
type* — a move or a move-ref, a compare under the `==` law, an arithmetic
family, a field's `Repr`, an element's `ElemRepr`, a box/own/release, an
interface call that a concrete receiver would devirtualize, an
`is_same_type` fold — goes through the **verb layer** (`pkg/body/verbs.rs`).
A verb takes the type it selects by and asks one question,
`types.mentions(ty, params)` (the door exists: `pkg/state/types.rs:289`):

- no parameter in the type → the concrete `Op`, as today;
- a parameter in the type → the deferred `KOp`, carrying the type as an
  expression over the parameters.

**The law of the deferral: an op chosen by a type that mentions a template
parameter is a deferred op.** Nothing else in the compiler decides what is
deferred, so the set cannot drift from the verb layer.

A consumer that meets an instantiation **specializes**: it substitutes the
parameters with its own local ids, resolves each type through the one
crossing door, and lowers each op through the same verbs' concrete target.
It reads the template and the declarations the template names — all data.

### The one crossing door

```rust
impl Types { pub(crate) fn place(&mut self, world: &World, key: &TypeKey) -> TypeId }
```

To use a dependency's type a package places its key into its own table:
a `Boot` key is the boot row; a `Decl`/`Iface` key is laid from the owning
package's `decls` and interned; a shape is interned over its placed
children. The result is memoized by key, so a declared type has exactly one
local row however many lanes place it. `place` is the **only** way a fact
about another package's type enters a compile.

### The Linker — the only minter

```rust
impl Linker<'_> { pub(crate) fn link(world: &World, root: &Spec) -> Result<Program, Vec<Diag>> }
```

1. **Number types.** Packages in topological order, each table in local
   order. `Boot` → its fixed id. `Decl`/`Iface` → one row per key (the first
   package to show it claims it; its structure is read from the owner's
   `decls`). Shapes → structural interning over program ids, children first.
   `Own` → a row per package.
2. **Number interfaces and slots** by key; derive `iface_slots` from the
   final descriptor table, as `Types::iface_slots` does today
   (`pkg/state/mod.rs:319-327`).
3. **Number bodies.** The same walk over `bodies`. A `Defined` body whose
   key is unclaimed takes the next fid and claims the key; a duplicate or an
   `Extern` maps to the claimed fid. **This is the duplication removal**: the
   diamond's three copies of `first<i32>` become one body, and the two
   dropped copies cost nothing but the compile that produced them.
4. **Number consts** by union on value (today's `ProgramBuild::konst`,
   `pkg/sink.rs:166-172`).
5. **Lower** each kept body through `lower_op`.
6. **Assemble** `Program` — types, descriptors, the sorted union of
   `type_impls`, the dispatch rows through the numberings, consts, funcs,
   offers.
7. **Prove, then finish.** Every reference resolves; every declared pair
   fills every slot (today's check, `graph/emit.rs:593-636`, moves here);
   `unsettled_id` (`program/walk.rs:354-362`); `Program::finish()`.

The program's function order is: packages in topological order, each
package's bodies in local order, duplicates skipped. Same source ⇒ same
order ⇒ the same `Program`.

### The proof grows to every reference

`Program::unsettled_id` becomes `unsettled_ref`: its walk gains the four
sites it cannot see today — fid, slot, iface id, const index
(`program/walk.rs:277-347`). The Linker is the one minter of all five
kinds, so one proof covers all five.

### The graphs

**The module graph is a DAG.** The loader's walk keeps a visiting stack; a
back edge is a refusal at the specifier's span. Rows stay key-sorted
(`session/load.rs:211` @fim) — the graph is **verified, not ordered**:
parsing never reads another file, and a package collects every file's
declarations before any body compiles, so no topological file order is
needed beyond the check. The `(spec, module path) → (Spec, ModuleId)` door
the author asked for exists: `ModuleEdges::resolve(from_file, spec)` yields
the stem (`mods/mod.rs:159` @fim) and `ModuleTree::row_of_key` yields the
row (`module_tree.rs:195` @fim).

**The PkgGraph is the manifests'.** From the root, every `deps` row (and the
root's `dev-deps`) is an edge to the package that answers that name;
recursion is cycle-guarded; the prelude is every node's virtual dependency.
A dependency nobody imports is still a node: it compiles, its exported
bodies ship, and its diagnostics surface.

### User journey

The same program, in the landed grammar:

```rut
// greet/src/index.rut — a library
export interface Shape { function area(self) -> f64; function name(self) -> str; }

export struct Circle implement Shape { public r: f64;
    public function area(self) -> f64 { return 3.14159 * self.r * self.r; }
    public function name(self) -> str { return "circle"; }
}

export function first<T>(xs: [T], fallback: T) -> T {
    if (xs.len() == 0) { return fallback; }
    return xs[0];
}

function shout(msg: str) -> str { return f"{msg}!"; }     // private: never crosses
```

```rut
// libb/src/index.rut            // libc/src/index.rut
import { first } from "greet";   import { first } from "greet";
export function head(xs: [i32]) -> i32 {
    return first(xs, -1);        export function word(xs: [str]) -> str {
}                                   return first(xs, "?");
                                 }
```

```rut
// app/src/index.rut — deps: libb, libc
import { head } from "libb";
import { word } from "libc";
import { first } from "greet";

offer function main() {
    let n = head([10, 20]);          // libb's body; libb specialized first<i32>
    let s = word(["a", "b"]);        // libc's body; libc specialized first<str>
    let m = first([10, 20], -1);     // app specializes first<i32> too
}
```

```text
              app
             /    \
          libb    libc
             \    /
             greet        deps: greet → (none); libb, libc → greet; app → libb, libc
```

| step | what happens |
|---|---|
| load | four packages parsed once; four key-sorted module trees |
| graph | nodes in topological order: `builtin`, `greet`, `libb`, `libc`, `app` |
| greet compiles | declares `Shape`, `Circle`, `first`, `shout`; lays `first`'s **template** (its `return xs[0]` is a deferred move of type `T`); compiles `Circle`'s methods and `shout`; answers its data — every id local, every key in a table |
| libb compiles | places `greet`'s types by key; its `head` meets `first<i32>` → takes greet's **template** → specializes it into its own table → records `instantiations: [ { generic: greet·index.rut·first, arguments: [i32] } ]` |
| libc compiles | the same, with `first<str>` |
| app compiles | `head` and `word` are `Extern` entries (libb's and libc's bodies); `first([10, 20], -1)` is specialized **again** — a second copy of `first<i32>` |
| Linker | numbers keys: one row per type; claims `first<i32>` for libb's copy and `first<str>` for libc's; **app's copy of `first<i32>` is dropped** and its call site is pointed at libb's fid; resolves `Extern`s; lowers; proves; finishes |

What a user notices: nothing, except the two law changes below. `rut run`
prints the same lines; `Compiled::ir_dump()` shows the same bodies in a
different order (each package's block together, duplicates gone).

**Observable changes.**

1. An import cycle between two files of one package now refuses:
   ```rut
   // a.rut                                // b.rut
   import { b } from "./b";                import { a } from "./a";
   ```
   ```text
   cyclic import — `a.rut` imports itself through `a.rut` -> `b.rut` -> `a.rut`
   ```
2. A dependency that is declared and never imported now compiles. A
   `deps` row naming a package nothing loaded answers is a diagnostic of the
   consumer's manifest rather than a silently skipped row.

### Diagnostics

| id | site | text |
|---|---|---|
| C1 | the loader's walk, a back edge | ``cyclic import — `{file}` imports itself through {through}`` (`through` = records joined ` -> `, closing on `{file}`); the landed ambiguity hint's channel |
| C2 | `PkgGraph::of_manifests`, an unresolvable row | `` `{consumer}` declares dependency `{name}` — nothing loaded answers it ``; the existing `ResolveError` rows for an ambiguous name (`session/error.rs:49-115`) |
| C3 | `PkgGraph::of_manifests`, a package cycle | ``cyclic import: `{dep}` is already being compiled`` (today's text, `graph/program.rs:244-250`; now unpositioned) |
| L1 | the Linker, an `Extern` no package defines | ``nothing defines `{owner}`'s `{decl}` — its body compiled nowhere`` |
| L2 | the Linker, a declared pair with an unfilled slot | today's text, unchanged (`graph/emit.rs:623-628`) |
| L3 | the Linker, an unsettled reference | today's `{site} carries type id {id}, which names no row` (`graph/emit.rs:641-645`), generalized to every reference kind |

Unchanged: every diagnostic a package's own compile records — a broken
exported generic body is refused **by its owner** when the template is
laid, whether or not anything instantiates it.

### Acceptance criteria

A reviewer can check the landed tree against each of these:

1. `rg -n '\b(Emitter|TyEmitter|ask_ty|lend_program|InPkg|InstKey|ModuleExports|ExportedFn|ExportedType|ExportedIface|ExportedInherent|ExportedGenericFn|CompiledPkg)\b' crates/*/src`
   is empty. `stage_tree_gate.rs`'s `RETIRED_SPELLINGS` lists every one.
2. `rg -n 'TypeId|Ast|Doc|PkgFiles|PkgScope' crates/rut-compiler/src/keyed crates/rut-compiler/src/link`
   is empty: the keyed IR and the Linker name no program id, no source, no
   tree. `crates/rut-compiler/tests/keyed_law.rs` pins it.
3. `rg -n 'Types::new\(\)' crates/rut-compiler/src` answers exactly
   `pkg/pipeline.rs` — every package mints its own table.
4. `crates/rut-driver/tests/keyed_link.rs` passes:
   - `a_diamond_keeps_one_body_per_key` — `first<i32>` and `first<str>`
     each ship once; every call site names the kept fid;
   - `an_extern_resolves_to_its_owner_s_body` — a call to greet's
     `Circle::area` written in libb and the same call written in libc both
     name greet's one fid;
   - `two_packages_anonymous_families_are_one_program_row` — two packages'
     `[i32]` are two local ids and one program row;
   - `same_named_declarations_in_two_packages_keep_their_own_bodies` —
     `final_id_falsifiers.rs:125`'s scenario, still `44`;
   - `the_program_is_identical_across_runs` — four compiles, `assert_eq!`
     on `Program` (the `param_trait_impls.rs:215-232` judge);
   - `an_extern_nobody_defines_is_one_diagnostic`;
   - `a_declared_but_unimported_dependency_compiles`.
5. `crates/rut-driver/tests/specifiers.rs`: "an import cycle between two
   files compiles" is replaced by `an_import_cycle_between_files_refuses`
   (message C1, at the specifier's span).
6. Every digest in `crates/rut-driver/tests/compile_bytes.rs` is re-pinned
   in Phase 3 and Phase 4 only, each with its declared delta written beside
   it; Phase 1 and Phase 2 move none.
7. `crates/rut-driver/tests/templates.rs` passes:
   `a_specialized_body_equals_the_directly_compiled_one` (every generic
   fixture, judged by the frozen digests), `a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer`,
   `specializing_reads_no_source` (a source gate).
8. The gates in §Gates are green at the end of every phase.
9. `keyed-package-law.md` is gone from the tree — the closing act at the
   end of Phase 4 has run.

---

## The law / decision cascade (binding on the implementer)

**K1 — A package compiles alone.** `pkg::compile(pkg, world, names) ->
PkgCompiledData` is a function. It borrows no other package's scope, AST,
table or sink. One compile is alive at a time; packages compile in
topological order.

**K2 — Keys name; local ids reference.** Every entity a package's data
mentions has a key. The data stores each key once and references it by its
local id. No program id exists before the Linker; no two packages' local
ids are ever compared.

**K3 — A key names a declaration.** `DeclKey { pkg, module, decl }` is the
one program-wide identity of a declaration — the triple `InPkg<T>` carries
today. `InPkg<T>` dies; `InFile<T>` stays (the filed-node law within a
package).

**K4 — The Linker alone mints ids.** It numbers keys once, resolves every
local reference through its package's tables, and lowers keyed ops to VM
ops. Nothing after it renumbers, and nothing before it mints a program id.

**K5 — One body per key ships.** Duplicates are removed by key; the copy
kept is the one compiled by the earliest node in topological order.

**K6 — A generic crosses as a template.** Its owner compiles it once, in
template mode, and lays the template in its data. A consumer that meets an
instantiation specializes the template — from data alone — into its own
tables and records it under `instantiations`.

**K7 — An op chosen by a type that mentions a template parameter is a
deferred op.** The verb layer is the only place the choice is made. The
specializer lowers a deferred op through the same verb's concrete target.

**K8 — `place` is the one crossing door for types.** A fact about another
package's type enters a compile only by placing its key. There is no
carried row, no re-spelled id, no second table of a dependency's types.

**K9 — The link reads data only.** `link/` names no `Doc`, `Ast`, `Pkg`,
`PkgFiles` or `PkgScope`. Names in data stay session-global `IdentId`s with
their `Name.text` sidecars (the one-way interner law is untouched).

**K10 — The module graph is a DAG; rows stay key-sorted.** An import cycle
between files is the refusal C1. The graph is verified, not ordered.

**K11 — The PkgGraph is the manifests'.** Every `deps` row (and the root's
`dev-deps`) is an edge. Compilation is no longer use-driven.

**K12 — The proof covers every reference.** `unsettled_ref` visits fid,
slot, iface id and const index beside `TypeId`; the Linker runs it and the
declared-fill check before `Program::finish()`.

**K13 — Boot rows never move.** Ids `0..BOOT_LEN` are the same in every
local table and in the program; a `Boot` key lowers to itself.

**K14 — Vocabulary.** The IR is *the keyed IR* (`keyed/`, prefix `K`:
`KOp`, `KFunc`); its record is `PkgCompiledData`; the stage that lays it is
`pkg::data::lay`; the minter is `Linker` in `link/`. *Unit*, *scope id*,
*park*, *carry*, *mirror* name nothing in `rut-compiler`.

**Decisions taken by default** (the author may overturn any before Phase 1):

| # | decision |
|---|---|
| 1 | the kept copy of a duplicated body is the earliest node's (K5) |
| 2 | `DeclId` is the declaration node's arena slot index — the number `InPkg<Handle>` already carries; no new mint |
| 3 | program function order = packages in topological order × local body order, duplicates skipped |
| 4 | the export snapshot's **read** half moves to the end of the schedule (it reads keys, which never shift); its **mint** half and the two root bands keep today's positions, so each package's body order is unchanged |
| 5 | module rows stay key-sorted; no topological re-numbering (K10) |
| 6 | `FuncCode.spans.1` stays a `ModuleId`; a function's package is its data's — unless Phase 0 finds a reader that needs the package (Ground truth 12) |
| 7 | the name table stays a parameter of the doors that intern (its spelling does not move) |
| 8 | a private generic lays no template: it compiles at its own package's call sites, as today |
| 9 | a closed-union exported generic keeps its enumeration (`generic_check::enumerate_closed_unions`): its owner compiles each member concretely |
| 10 | `ModuleExports` and the `Exported*` rows die; `PkgCompiledData.decls` is their successor (no external reader exists) |
| 11 | the Linker is crate-private; the root public face stays the 33 names `public_face.rs:16-50` pins |
| 12 | parallel compilation stays unscheduled: the law permits it, nothing starts it |

**L15 — What dies, in the change that replaces it.**

| area | what dies |
|---|---|
| graph | `Emitter` and all of `graph/emit.rs` (`emit`, `instantiate`, `compile_body`, `compile_body_inner`, `compile_all`, `finish`), `Instantiation`, `CompiledPkg.scope` (the parked name world), `take_compiled`/`put_compiled`/`put_node` |
| capability | `TyEmitter`, `ask_ty`, every `emit: &mut Emitter` parameter, `FnCompiler.emit` |
| sink | `ProgramBuild` (`pkg/sink.rs`), `Build::{lend_program, scratch_program, copy_host_sigs_from, reserve_scratch, mint_member_stub}`; `Build` owns the package's code outright |
| keys | `InPkg<T>`, `InstKey` (→ `BodyKey`), the `InPkg<AnyHandle>`-keyed maps on `Types` |
| exports | `ModuleExports`, `ExportedFn`, `ExportedConst`, `ExportedType`, `ExportedIface`, `ExportedInherent`, `ExportedMethod`, `ExportedGenericFn` (rut-ir), `pkg/exports.rs`'s `snapshot` position, `ProgramOutput.exports` |
| type asks | `Emitter::instantiate` and the two `ask_ty` sites; the carried-row placement in `pkg/bind.rs` |
| graph | the site-less/import-site collection split in `ProgramGraph::collect`; the cycle-tolerant file walk in `mods/edges.rs` |
| proofs | `unsettled_id` (→ `unsettled_ref`) |
| tests | `emit_instantiation.rs`'s "beside its owner" order pins; `modules.rs:226`; the landed `specifiers.rs` cycle pin; the nine `compile_bytes` digests (re-pinned) |

---

## Ground truth

Read at `0ab879b3` unless marked. *(survey)* marks a read-only pass's
citation, re-read by Phase 0.

1. **The walk mints one table and one sink.** `graph/walk.rs:35-69`;
   `Types::new()` and `ProgramBuild::new()` at `:65-66` are the only
   production sites (*survey*).
2. **A compile borrows them.** `pkg/pipeline.rs:49-59`; `Build.program:
   &'r mut ProgramBuild` at `pkg/build.rs:51`; `lend_program` `:82-83`.
3. **The ask.** `graph/emit.rs:72-122` (`instantiate`), `:129-142` (`emit`),
   `:162-255` (`compile_body`), `:260-390` (`compile_body_inner`); the
   body-ask sites `foreign_generic.rs:205`, `foreign_struct.rs:373`,
   `trait_static.rs:452-453` and `:504`, `member.rs:78-81`, `mono.rs:259`;
   the type-ask sites `resolve/inst.rs:216`, `resolve/ty.rs:217`
   (*survey* for the site list).
4. **The parked name world.** `CompiledPkg { pkg, scope, exports }`
   `graph/program.rs:39-43`; `take_compiled` `:148-160`.
5. **Why the interner is a parameter.** `pkg/state/mod.rs:214-220`: "two
   compiles intern at once during a nested emission".
6. **Keys today.** `filed.rs:52-58`; `pkg/state/mono.rs:63-67`;
   `pkg/state/mod.rs:102-108`.
7. **Export rows carry program ids.** `crates/rut-ir/src/program/exports.rs:22-214`
   (*survey*); no reader outside `rut-compiler`/`rut-ir` (*survey*).
8. **Id carriers.** `Op::map_type_ids` `program/walk.rs:121-195` (13
   carriers); `Call.func`, `MakeClosure.func`; `CallI.slot` `ops/op.rs:289-298`;
   `Const.k`; `TyKind::IfaceObj.iface_id` `types/kind.rs:92-98`; the walk
   visits `TypeId`s only, `program/walk.rs:277-347` (*survey*).
9. **Boot rows are fixed.** `types/table.rs:7`, `types/boot.rs:51-58`,
   `pkg/state/mod.rs:223` (*survey*).
10. **`intern` is a scan keyed on `(name.id, inst, kind)`; `push` never
    dedups.** `types/table.rs:103-119` (*survey*).
11. **`finish`.** `graph/emit.rs:536-658` (declared-fill check `:593-636`,
    `unsettled_id` `:641`, `p.finish()` `:653`); `Program::finish`
    `program/finish.rs:18-64`; `unsettled_id` `program/walk.rs:354-362`
    (*survey* for rut-ir lines).
12. **Spans carry a package-local module index.** `program/code.rs:49-51`
    (*survey*), written at `pkg/body/code.rs:243-246`; no reader of
    `.spans.1`'s package was established this session.
13. **The generic check compiles into a scratch sink.**
    `pkg/generic_check.rs:147-257`; placeholder stubs `pkg/mono.rs:104-111`.
14. **The body compiler is fused.** `pkg/body/mod.rs:1-6`.
15. **Type-driven op selection.** the counts in §Current situation 6;
    `Types::mentions` `pkg/state/types.rs:289`.
16. **Collection today.** `graph/program.rs:180-305`: sites, then the
    site-less declared trees, then the prelude; a package cycle is
    `:244-250` and `:286-293`.
17. **The landed vocabulary.** `ModuleSource { text, file }`
    (`mods/mod.rs:41-46` @fim), `key_of` (`:141` @fim), `resolve` (`:159`
    @fim), `row_of_key` (`module_tree.rs:195` @fim), rows sorted by key
    (`session/load.rs:211` @fim), `Head { Dep, Own, Unresolved }`
    (`graph/program.rs:90-98` @fim), `graph/imports.rs`. File import cycles
    are legal there: `fim:472-475`, pinned by `fim:773-774`.
18. **The book today.** `docs/src/reference/compiler.md:124-149`
    ("instantiation is emitted beside its owner");
    `compilation-model.md:41-45` ("Compilation is use-driven") and `:59-74`.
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
    `PKG_DIRS[5]`), `:330-369` (`RETIRED_SPELLINGS[38]`);
    `public_face.rs:16-50` (33 names), `:84-114` (internal files);
    `word_gate.rs:27-49` (`RETIRED[21]`, including `linker` and `link::`);
    `body_home_gate.rs:31-260` (`INVENTORY[57]`) (*survey*).
21. **Pins that move.** `compile_bytes.rs:346-411` (nine digests);
    `emit_instantiation.rs:183,212,262,380,428`;
    `final_id_falsifiers.rs:125,177,222`; `modules.rs:226`
    (*survey*).
22. **`GraphOutput` is spelled by field literal in 60 test files**
    (57 in `rut-driver`, 3 in `rut-compiler`) — its fields do not change
    (*survey*).
23. **rut-lsp reads `.graph.diags` and the module laws, never
    `.program`** (`feature/check.rs:262-274`) (*survey*).
24. **A stage's `Err` with no diagnostic is silent.**
    `pkg/pipeline.rs:66-69` turns it into empty exports; with
    `pkg/body/member.rs:78-81` this is the shape behind an observation made
    this session (a dependency's exported generic with a broken body let a
    program link with no diagnostics and no offer). K6 closes it: the
    template is laid by the owner and its diagnostics are the owner's.

---

## Contracts (binding across tasks and crates)

```rust
// crates/rut-compiler/src/keyed/key.rs
pub(crate) struct DeclId(pub u32);
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct DeclKey { pub pkg: Spec, pub module: ModuleId, pub decl: DeclId }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum TypeKey { /* the shape in §Expected behaviour */ }
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct BodyKey { pub decl: DeclKey, pub args: Vec<TypeKey>, pub origins: Vec<TypeKey> }
pub(crate) struct LocalDecl(pub u32); pub(crate) struct LocalTy(pub u32);
pub(crate) struct LocalFn(pub u32);   pub(crate) struct LocalIface(pub u32);

// keyed/op.rs
pub(crate) enum KOp { /* Op's 74 variants with the operands re-spelled per the table; + the deferred variants */ }
impl KOp {
    /// every local reference, by kind — the Linker's and the proof's one walk over a body
    pub(crate) fn for_each_ref(&self, f: &mut dyn FnMut(Ref));
    /// rewrite the references in place — the lowering's second half
    pub(crate) fn map_refs(&mut self, f: &dyn Fn(Ref) -> Ref);
}
pub(crate) enum Ref { Ty(LocalTy), Fn(LocalFn), Iface(LocalIface), Const(u32) }

// keyed/func.rs
pub(crate) struct KFunc {
    pub name: Box<str>, pub params: Vec<LocalTy>, pub ret: LocalTy, pub n_captures: u32,
    pub regs: Vec<LocalTy>, pub argv: Vec<Reg>, pub labels: Vec<Label>,
    pub code: Vec<KOp>, pub spans: Vec<(u32, ModuleId, u32)>, pub pos: Vec<(u32, u32)>,
    pub host: Option<Box<str>>,
}

// keyed/template.rs
/// one exported generic: its body compiled once against its parameters
pub(crate) struct Template {
    pub decl: LocalDecl, pub params: Vec<IdentId>,
    pub params_ty: Vec<TypeExpr>, pub ret: TypeExpr, pub regs: Vec<TypeExpr>,
    pub argv: Vec<Reg>, pub labels: Vec<Label>, pub code: Vec<KOp>,     // deferred ops allowed
    pub n_captures: u32,
}
/// a type as a template sees it: a `TypeKey` whose leaves may be the template's own parameters
pub(crate) type TypeExpr = TypeKey;

// keyed/mod.rs
pub(crate) struct PkgCompiledData { /* the record in §Expected behaviour */ }
pub(crate) enum BodyEntry { Defined(KFunc), Extern(BodyKey) }

// pkg/state/keys.rs — the Keys capsule (the stage-capsule law)
pub(crate) struct Keys { /* TypeId <-> TypeKey, both directions; one per compile */ }
impl Types { pub(crate) fn place(&mut self, world: &World, key: &TypeKey) -> TypeId; }

// pkg/data.rs — the keying stage (was pkg/exports.rs's read half)
pub(crate) fn lay(pkg: &Pkg, scope: &PkgScope, types: &Types, build: &Build, keys: &Keys,
                  bound: &[BoundDep]) -> PkgCompiledData;

// link/mod.rs
pub(crate) struct Linker<'w> { /* the world, the node order, the five numberings — private fields */ }
impl<'w> Linker<'w> { pub(crate) fn link(world: &'w World, root: &Spec) -> Result<Program, Vec<Diag>>; }

// graph/walk.rs
pub(crate) fn compile_pkgs(table: &PackageTable, root: &Spec, names: &mut Interner) -> GraphOutput;
//   collect → gate → `for node in order { data[node] = pkg::compile(..) }` → `Linker::link`

// graph/program.rs
impl ProgramGraph { pub(crate) fn of_manifests(table: &PackageTable, root: &Spec) -> Result<ProgramGraph<'_>, Vec<Diag>>; }

// mods/mod.rs — the cycle refusal rides the existing refusal vocabulary
pub(crate) enum SpecRefused { Bare, Escapes, Ambiguous, NoIndexRut, Missing, Cycle(Vec<String>) }

// rut-ir
impl Program { pub fn unsettled_ref(&self) -> Option<(String, u32)>; }   // replaces unsettled_id
```

Names this plan coins, defined once:

- **the keyed IR** — `keyed/`: the data every package answers and the only
  thing the Linker reads.
- **the verb layer** — `pkg/body/verbs.rs`: the one home that picks an op
  by a type; two targets, the concrete `Op` and the deferred `KOp`.
- **template mode** — the body compiler running with parameters in scope,
  every verb answering through its deferred target.
- **to specialize** — `(Template, substitution) → KFunc`, by data alone.
- **to place** — `Types::place`: a key becomes a row of the table in hand.
- **the `World`** — the walk's read-only view of the data compiled so far,
  `&[(Spec, &PkgCompiledData)]`, asked by `Spec`.
- **an `Extern`** — a body entry with a key and no code: a reference to a
  body another package compiled.

---

## Phases

### Phase 0 — Verify the base and finish the measurement (no code moves)

**Precondition.** The file-is-the-module law is on `main` (rebased, merged,
tree clean). Nothing in this phase touches `crates/`.

Five read-only tasks; each writes its answer into this plan.

**Task A — Re-cite.** Every `path:line` in §Ground truth on the real base;
every `@fim` becomes a plain citation; every *(survey)* mark is either
re-read and kept or corrected. Confirm by grep that the landed names in
§Contracts exist: `ImportIndex`, `ImportTarget`, `resolve_imports`,
`key_of`, `row_of_key`, `SpecRefused`, `resolve_dep`, `ExportedNamespace`.

**Task B — The deferral table.** For every site in §Current situation 6
(`is_ref`, `repr_of`, `elem_of`, `law_of`, `eq_law_of`, the `arith`/`cmpop`/
`bitop`/`wrap_arith` families, every `TyKind::` match under `pkg/body`):
`path:line`, the ops chosen, the type fact read, and one verdict —

- *template-time* — decided with the parameter's bounds alone (stays in the
  template compile);
- *deferred* — needs the concrete argument (becomes a `KOp`).

**Output:** the closed list of deferred ops, each with the verb that
produces it and the concrete ops it lowers to. Phase 2 implements exactly
this list and `templates.rs`'s falsifier proves it complete.

**Task C — The span readers.** Who reads `FuncCode.spans.1` (VM trace,
driver symbolication) and whether any of them needs the function's
package. **Output:** decision 6 confirmed, or a `Program` field named.

**Task D — The type-ask audit.** For each `ask_ty` caller
(`resolve/inst.rs:216`, `resolve/ty.rs:217`) and each `Types::instantiate`
arm (`state/types.rs:829`, `:981`, `:1237`): what it reads from the
**owner's** scope or AST that the carried template row lacks. **Output:**
the facts a **type template** in data must carry (`decls`' struct/interface
records), and whether any body can be asked with non-empty `origins`
across a package (if so, it is a template too — the same mechanism).

**Task E — The declared-row audit.** How a declared struct/enum row enters
the table (`push` or `intern`), and whether two packages' same-named,
same-shaped structs share a row today (Ground truth 10). **Output:** the
placement rule for `TypeKey::Decl` and the status of
`final_id_falsifiers.rs:125`.

**Exit.** All five outputs reviewed; Phases 1–4 amended where an output
contradicts them.

### Phase 1 — Two independent preparations (the bytes do not move)

Every existing test passes unchanged, including all nine `compile_bytes`
digests.

**Task A — The keyed IR vocabulary.** Scope: `crates/rut-compiler/src/keyed/**`
(new), `src/lib.rs` (one `mod keyed;`), the three gate lists that enumerate
files (`stage_tree_gate.rs`, `public_face.rs:84-114`, `capsule_gate.rs` if a
capsule type appears), and a new `crates/rut-compiler/tests/keyed_vocab.rs`.

- `key.rs`, `op.rs`, `func.rs`, `template.rs`, `mod.rs` per §Contracts.
- `KOp` mirrors `Op` variant for variant — the 74 real variants of
  `ops/op.rs:7-514` (the 75th, `Pad`, is a layout pin with no keyed form) —
  with the operands re-spelled per the table; the deferred variants are
  **not** added yet (Phase 2 lays them from the deferral table).
- `KOp::for_each_ref` / `map_refs`; `lower_op(&KOp, &Numbering) -> Op` with
  no wildcard arm.
- `keyed_vocab.rs`: (1) a source gate — `keyed/` names no `TypeId`, no
  `Doc`/`Ast`; (2) `lower_op` has no `_` arm; (3) a value test per operand
  family: a hand-built `KOp` lowers to the hand-built `Op`; (4) `TypeKey`
  and `DeclKey` hash and compare by structure.

**Task B — The verb layer.** Scope: `crates/rut-compiler/src/pkg/body/**`
and `body_home_gate.rs`.

- `pkg/body/verbs.rs`: one verb per selection family, each taking the type
  it selects by (move, compare, arithmetic, bit, field get/set, element
  get/set, box/own/release, opt compare, the interface call).
- Every site in Phase 0's deferral table routes through its verb; no site
  reads `is_ref`/`repr_of`/`elem_of`/`TyKind` to choose an op outside the
  layer. The emitted `Op`s are byte-identical: the digests are the
  judge.
- `body_home_gate.rs`'s `INVENTORY` gains `verbs.rs`; the function and file
  budgets hold (sites only shrink).

**Gates.** §Gates, all green; `compile_bytes.rs`, `param_trait_impls.rs`
and `emit_instantiation.rs` pass with no edit.

### Phase 2 — Templates: the ask dies (the bytes still do not move)

**Law in this phase:** K6, K7, K9. The table is still the walk's one table
and ids are still final at their mint — this phase changes **who compiles
an instantiation and from what**, nothing else. The judge is unchanged
bytes: every digest in `compile_bytes.rs` and every order pin in
`emit_instantiation.rs` stays as it is.

**Task A — Template mode and the specializer.** Scope: `pkg/body/**`,
`keyed/template.rs`, `pkg/templates.rs` (new), `pkg/generic_check.rs`,
`pkg/state/keys.rs` (new), `pkg/state/mod.rs`.

- The `Keys` capsule: every row minted or placed records its key, both
  directions. `InPkg<T>` → `DeclKey`; `InstKey` → `BodyKey`; the
  `InPkg<AnyHandle>`-keyed maps on `Types` key by `DeclKey`.
- The deferred `KOp`s, exactly Phase 0's list. Each verb gains its second
  target: `types.mentions(ty, params)` selects it.
- `templates::lay` replaces `generic_check::check`: each exported generic
  compiles once in template mode into a `Template`; its diagnostics join
  the package's one list; `Types::mark`/`rollback` keep the check's rows
  out of the tables, exactly as today.
- `specialize(template, subst) -> KFunc`, then `lower_op` into the table in
  hand: types by `place` (in this phase: the key's row in the one table),
  body references by `BodyKey` through `bodies`, a nested instantiation by
  recursing (memoized by key).

**Task B — The ask is removed.** Scope: `graph/**`, `pkg/{pipeline,bodies,
mono,roots,exports}.rs`, `pkg/{state,resolve,declare}/**` outside Task A's
files, `crates/rut-compiler/tests/{capsule_gate,pkg_pipeline_gate,stage_tree_gate,word_gate}.rs`.

- The six body-ask sites call the specializer on the owner's template; the
  two type-ask sites lay the row from the owner's type template in data
  (Phase 0 Task D's facts).
- `Emitter::{emit, instantiate, compile_body, compile_body_inner}`, `TyEmitter`
  and `ask_ty` die; `emit` leaves every stage signature and
  `FnCompiler`'s field list (`capsule_gate.rs:303-316` re-pinned to 11).
- `CompiledPkg` parks no scope: a compiled node carries its templates.
- `Build::{lend_program, reserve_scratch, mint_member_stub}` and
  `scratch_program` die with their last caller.
- `pkg_pipeline_gate.rs` loses its two `graph/emit.rs` exceptions.

**Tests.** New `crates/rut-driver/tests/templates.rs`:
`a_specialized_body_equals_the_directly_compiled_one` (the frozen digests
over every generic fixture), `a_broken_exported_generic_is_refused_by_its_owner_with_no_consumer`,
`specializing_reads_no_source` (a source gate over `pkg/specialize`'s
files), `a_template_leaves_nothing_in_the_program`
(`final_id_falsifiers.rs:177` re-pinned). `final_id_falsifiers.rs:125` and
`:222` pass unchanged.

### Phase 3 — Local worlds and the Linker

**Law in this phase:** K1–K5, K8, K9, K12, K13. Ids are local; the Linker
mints.

**Task A — A package owns its tables.** Scope: `pkg/**`, `keyed/mod.rs`.

- `pipeline::compile(pkg, world, names) -> PkgCompiledData`: `Types::new()`
  moves inside it (the one site); `Build` absorbs `ProgramBuild`
  (`pkg/sink.rs` dies); the generic check's private sink stays private to
  the package.
- `pkg/bind.rs` binds from the dependencies' **data** by key; `Types::place`
  is the one crossing door; the carried-row placement dies.
- `pkg/exports.rs` → `pkg/data.rs`: `data::lay` answers `PkgCompiledData`;
  the snapshot's read half runs at the end of the schedule (decision 4);
  `ModuleExports` and the `Exported*` rows leave rut-ir.
- `roots::templates` and `enumerate_closed_unions` read the generic surface
  from the scope's tables, not from the export snapshot.

**Task B — The Linker.** Scope: `link/**` (new), `graph/walk.rs`,
`graph/program.rs`, `graph/inputs.rs`, `crates/rut-ir/src/program/{walk,finish,mod}.rs`,
`crates/rut-ir/src/program/exports.rs` (deleted), `crates/rut-ir/tests/{type_sites,surface_audit}.rs`.

- `link/{mod,number,lower,assemble}.rs` per §Expected behaviour; the
  `Linker` capsule.
- `graph/walk.rs`: collect → gate → compile in order → `Linker::link`;
  `graph/emit.rs` is deleted; a node is `Collected` or `Compiled(PkgCompiledData)`.
- `unsettled_id` → `unsettled_ref`: the walk gains the fid, slot, iface and
  const sites; `type_sites.rs` is re-pinned to name them.

**Tests.** `compile_bytes.rs` re-pinned (declared deltas: a package's block
is contiguous; duplicates are gone; ids follow key order). The order pins in
`emit_instantiation.rs` flip to "the instantiation sits in each consumer's
block". New `crates/rut-driver/tests/keyed_link.rs` (acceptance 4) and
`crates/rut-compiler/tests/keyed_law.rs` (acceptance 2 and 3).

**Gates re-pinned.** `capsule_gate.rs` (`CAPSULES`: −`graph/emit.rs Emitter`,
−`pkg/sink.rs ProgramBuild`; +`link/mod.rs Linker`, +`pkg/state/keys.rs Keys`);
`stage_tree_gate.rs` (`PKG_FILES`: −`sink.rs`, `+data.rs`; `PKG_DIRS`
unchanged; the top-level list gains `keyed` and `link`);
`public_face.rs:84-114` gains `link/*` and `keyed/*`;
`word_gate.rs` un-retires `linker` and `link::` and retires `Emitter`,
`TyEmitter`, `ask_ty`, `lend_program`, `InPkg`.

**Prose.** `docs/src/reference/compiler.md` (the pipeline, the stage table,
the "Monomorphization" section) and `compilation-model.md:59-74`;
`AGENTS.md` laws 2, 4, 5 and 7, the stage-capsule list, the
package-pipeline law's seam sentence, the stage-tree's `pkg/` inventory.

### Phase 4 — The two graph laws

**Law in this phase:** K10, K11.

**Task A — File import cycles refuse.** Scope: `crates/rut-compiler/src/mods/**`,
`crates/rut-lsp/src/load/**`, the driver's pack and mount lanes where they
surface a refusal, `docs/src/tutorial/modules.md`,
`docs/src/reference/modules-and-visibility.md`.

- `ModuleEdges::resolve_graph` keeps a visiting stack; a back edge is
  `SpecEdge::Refused { why: SpecRefused::Cycle(chain) }`;
  `refusal_msg` gains the C1 sentence.
- `specifiers.rs`: the cycle pin flips to the refusal;
  `modules.rs:226`'s scenario re-homes on the specifier grammar.
- The editor's dep walk shows the C1 hint beside its ambiguity hint.

**Task B — The PkgGraph is the manifests'.** Scope: `crates/rut-compiler/src/graph/program.rs`,
the collection half of `graph/walk.rs`, `session/mod.rs`'s doc,
`docs/src/reference/compilation-model.md`.

- `ProgramGraph::of_manifests`: every `deps` row (and the root's
  `dev-deps`) is an edge; the site/import-site split dies; diagnostics C2
  and C3.
- `keyed_link.rs` gains `a_declared_but_unimported_dependency_compiles`;
  `modules.rs:458` and `dep_dedup.rs` re-pin where they assert an unimported
  dependency's absence.
- `compilation-model.md:41-45` reverses: compilation is manifest-driven.

**Gates.** §Gates; the wasm lane runs because `SpecRefused` gains a variant
the editor's wire may carry (`build:wasm` + `test:e2e` at minimum);
`book_blocks` because book code moves.

### The closing act — this plan is removed

The author's order: **after the last phase, delete this plan.** Once Phase
4's gates are green and its plan-alignment review has run, the same change
— or the commit right after it — deletes `keyed-package-law.md` from the
repository root. From then on the law's text lives in exactly two places,
which is where an implementer reads it: `AGENTS.md` (the keyed-package law,
the template law, the stage-capsule list, the stage-tree inventory) and the
book (`docs/src/reference/compiler.md`, `compilation-model.md`, the modules
pages). The plan stays reachable in history
(`git show 48292d8a:keyed-package-law.md`); no second copy is kept anywhere.

---

## Gates

At the end of every phase, from the repository root:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo clippy --workspace --all-targets --target wasm32-unknown-unknown   # Phase 4 only (the editor's wire)
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

Only the tests each phase touches:

```sh
cargo nextest run -p rut-compiler                      # the gate suite flips with every phase
cargo nextest run -p rut-driver --test compile_bytes --test emit_instantiation --test final_id_falsifiers
cargo nextest run -p rut-driver --test templates --test keyed_link                     # as each lands
cargo nextest run -p rut-driver --test specifiers --test modules --test dep_dedup       # Phase 4
cargo nextest run -p rut-ir --test type_sites --test surface_audit                     # Phase 3
cargo nextest run -p rut-lsp --test walk                                                # Phase 4
```

Never the full workspace suite. `mdbook build docs` after any book edit.
The wasm release lane (`cd integrations/vscode-extension && npm run release
-- --dry-run`) in Phase 4 only, if the ABI moves.

---

## Out of scope

- **Parallel compilation.** K1 permits it — packages are independent
  functions over data — and nothing schedules it.
- **A compile cache, bytes on disk, or any encoding of `PkgCompiledData`.**
  The record is self-contained data (the author's decision); it is not
  written anywhere.
- **Separate compilation.** A consumer still reads its dependency's
  declarations through data placed by key; a world in which a package
  compiles without its dependencies present is a later plan.
- **Lifting the sibling rule** (two modules may not each declare
  `function dup`). `DeclKey` carries the module, so the rule loses its
  mechanism — a language change, not this plan's.
- **Merging the two root bands into one.** The seam's read half moves; the
  bands keep their order so each package's body order does not move.
- **The optimizer.** `pkg/body/opt/**` is untouched; it runs where it runs
  today, inside the body compile.
- **The VM's tables**, beyond the proof's new sites. `Program`'s shape is
  the contract; the machine boots it as-is.
- **`FuncCode.spans` and a per-function package tag**, unless Phase 0 Task C
  finds a reader.
- **The stale wasm32 path `examples/05-todolist-web/src/web_dom.rs:246-262`**
  (it names a private and a nonexistent compiler item); it belongs to the
  landing.
- **Human acts.** Nothing is published, deployed or version-bumped; the
  std's surface does not move; the demo's wasm copy is not refreshed.

---

## Pre-flight audit

1. **A stated law?** K1–K14; every edit below is derived from one.
2. **Symptom-only edits?** None: the verb layer, the templates and the
   Linker each exist because a clause demands them.
3. **What dies?** L15, beside what replaces it.
4. **Fresh restart?** Written from scratch for "packages compile alone",
   this is the shape: keys, local ids, one minter, templates as data.
5. **Kept for compatibility?** Nothing; `ModuleExports` dies with its last
   reader.
6. **Facts cited?** §Ground truth; *(survey)* marks and `@fim` are Phase 0's
   first act.
7. **Current situation with folded code?** §Current situation 1–3, 6.
8. **Expected behaviour and user journey?** §Expected behaviour, in the
   landed grammar.
9. **Disjoint parallel tasks?** Phase 1 (`keyed/**` vs `pkg/body/**`) and
   Phase 4 (`mods`+editor vs `graph`+book) — no shared file; the book pages
   they touch are different files.
10. **Every phase green?** §Gates per phase.
11. **A stranger could implement it?** With Phase 0's five outputs in hand,
    yes; without them, the deferral list and the type-template facts are
    named gaps, not assumptions.
12. **Out of scope explicit?** Yes, including the human acts.
