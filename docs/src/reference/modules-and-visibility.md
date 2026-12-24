# Modules and visibility

Module scope contains **declarations only** — every statement lives
inside a function, and **loading a module executes nothing**. Visibility
is private by default, with package-scoped forms for libraries.

## Module structure

Allowed at module scope:

| Declaration | Spelling |
|---|---|
| import | `use pkg::{ A, B };` / `use pkg::A;` / `use pkg::a::b::{ C };` — `pub`-prefixed to re-export (see below); a **top-level** declaration (see [Uses](#uses)) |
| child module | `mod name;` / `pub mod name;` — declares a **file module** |
| binding | `const name: T = expr;` (also under `pub`) |
| enum / struct / interface | `enum E { .. }`, `struct C { .. }`, `interface I { .. }` — a struct body declares its own fields and methods |
| function | `fn f(..) { .. }`, `async fn f(..) { .. }` |
| offer fn | `offer fn f(..) { .. }` |
| alias | `type X = A;` (see [Type aliases and union bounds](type-aliases.md)) |

`let` is a function-local binding; a module-scope `let` is a diagnostic
naming the `const` fix.

Anything else — calls, any statement — is a compile error:
*statements are not allowed at module scope — modules contain
declarations only*.

`host fn` / `host async fn` declarations are bodiless signature rows
the embedding Rust binds: any module of any package may declare them
beside ordinary source; `host` is the embedder's linkage, never a
second language mode. The engine's own surface is `builtin`, whose
`intrinsic` declarations the compiler implements. `intrinsic primitive
<boot> { .. }` is builtin's ambient boot vocabulary — a top-level item
in builtin's source, taking no visibility.

### File modules (`mod`)

A `mod NAME;` declaration mounts a **file module**. The child has two
spellings, probed beside the declaring file in order (the whole tree
under the package's `src/` shell — [Project
structure](project-structure.md)):

1. the **directory form** — `NAME/mod.rut`;
2. the **single-file form** — `NAME.rut` in the same directory.

Both spellings present is a loud ambiguity error naming both — the
mount is undecidable until you delete one. There are no inline
`mod X { .. }` blocks anywhere — files are the one mechanism, ONE mod
grammar in every module file; a stray block
is the ordinary ``expected `;` `` error. The package's
root module is `src/mod.rut` under its manifest ([Project
structure](project-structure.md)); a child's own declarations may
declare grandchildren (`layout/mod.rut` declaring `pub mod grid;`
mounts `layout/grid/mod.rut`), recursively — the whole tree under
`src/`. Mounting follows
declarations in source order, cycle-guarded by file identity; a
repeated name mounts once. A missing child (under both spellings) or
a directory without its `mod.rut` is a loud error naming the
spellings. Logical mod paths are unchanged by the spelling — a
single-file `imp.rut` mounts at module path `imp` exactly as the
`imp/mod.rut` directory would, so qualified positions, uses, and
visibility read identically over either shape. `mod` versus `pub mod`
feeds the same visibility law every declaration follows (below): a
`pub mod` child's `pub` members cross packages; a plain `mod` child is
the package's own. A `host fn` row under a `mod` child registers
path-qualified (`pkg::net::name` — the registration scope is the
package name; [Host fns](host-fns.md)).

### Uses

```rut
use ink::Logger;

offer fn main() {
    let log = Logger::new("uses");
    let v: [i32] = [];
    log.info(f"{v.len()}");
}
```

```text
0
```

The use path is **`pkg::` followed by module segments**: the head is
the mounted package's bare `[a-zA-Z0-9_]+` name — or the consumer's
own package (its name, or one of its `mod` edges; see the
intra-package import below) — then zero or more **module segments**
walking the package's file modules, then the leaf — a brace list of
names, or a single name:

```text
use tur_kit::layout::grid::Cell;       // one name from a nested module
use tur_kit::layout::{ Column, Span }  // several names from a module
use ink::Logger;                       // the degenerate root path
```

Importing a *module itself* (`use tur_kit::layout;`) is an error —
modules are namespaces, not values; the diagnostic names the fix
(spell a name at the leaf). rut is fully statically typed: the
compiler resolves every used name and knows from usage whether it
lands in type position (`Column` in an annotation) or value position
(`Logger::new(..)`), so there is nothing for the user to annotate. A use
line may spell only what the target exports: a name the target doesn't
declare is rejected at the use line itself —
`` `ink` has no `Nope` — unknown import `` — not later, at a call site
that might never be written. An unreferenced use name is a lint, not
an error.

**A `use` is a top-level declaration.** Imports, exports and re-exports
happen at the top level of a file only — a `use` (private import, or
`pub use` re-export) inside a function body is refused by the grammar
with **one** diagnostic at the keyword, and the body's other statements
parse whole:

```text
`use` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body
```

"Inside a body" is any block: a function or method body, a loop or
`if` body, a lambda, an `async { .. }`. A bare `pub` at a statement head
gets its own sentence — `` `pub` marks a top-level declaration —
exports and re-exports live at the top of a file, not inside a body ``
— and a use clause spelled inside a struct body is refused with the
`use` sentence (a struct body declares fields and methods). There is no
local import: a name a function needs is bound at the file's top level,
where every other name of the file binds.

**Every leaf must bind — at the use line.** Validation is total and
it happens where the `use` was written, before any body compiles: a
leaf that binds nothing in its own file is a hard error there. A name
the target declares but does not export — a private row — names the
fix on the exporter's side:

```text
`helper` is not exported by `pkga` — mark it `pub` there
```

(a qualified leaf names the walked module: `` not exported by
`pkga::layout::grid` ``; the intra-package lane keeps its own
visibility spelling, naming both files). A dependency binds through
its compiled exports — the rows the dependency's own compile
published — so a name those exports never carried states the
bare law: `` `leaf` is not exported by `pkga` — nothing
binds in this file ``. The rows carry the field dial too — every
carried struct field stamps its visibility — so a member access on a
dep struct gates from the carried rows, exactly as source does: only a
`pub` field crosses the package line — `pub(pkg)` and `pub(super)`
stop at the package boundary — and anything stricter refuses, naming the
origin package — `` `Box.v` — `v` is private to package `dep` —
declare it `pub` to cross ``.

**A `use` names its leaves — there is no `*`.** The glob leaf is gone
from the grammar, in both of its spellings — bare at the leaf
(`use tur_kit::layout::*;`) and inside a brace list
(`use tur_kit::{ Cell, * };`). A `*` on a use line is a parse error at
the star, naming the fix:

```text
there is no `*` in a `use` — a `use` names its leaves (`use pkg::{ A, B }`)
```

Every name a file binds, it spells: its own declaration, or an explicit
leaf on one of its `use` lines. To bring a module's names into a file,
list them — `use tur_kit::layout::{ Cell, Column, Span };`.

**A `use` binds its own file.** The binding a `use` creates is
visible in the file that wrote it and nowhere else: every file of a
multi-file package spells its own imports, the root's `use` never
feeds a child module's file, and a sibling's never feeds its
sibling's. There is no ambient fallback beyond the engine's own names
(the primitive items below); beyond them, a bare dep name resolves in a file
iff that file's own `use` bound it, and a miss at the call site says
exactly which fix applies — the name rides another file's use:

```text
`fetch` is bound by a `use` in the root module — write the `use` in this file
```

(intra-package bindings add where that file imported it from), or the
name is a mounted export no use spells at all:

```text
`dup` is not bound — no `use` statement names it
```

**One name, one leaf, per file.** The name law is NAME-level, not
package-level, and it covers every module-scope binding — not just
use leaves. A file's scope binds each name at most once, by a
declaration of any kind (struct, enum, interface, alias, fn,
module `const`, `mod` edge) or by a use leaf; the SECOND spelling of a
name in the same file errors, citing the first:

```text
struct Widget { }        // fine
fn Widget() { }         // ERROR: duplicate name `Widget` — the struct already declares it in this file
```

```text
use pkga::{ x };
use pkgb::{ x };
// duplicate name `x` — `use pkga::{ x }` (mod.rut) already binds it in this file
```

`use pkga::{ x }; use pkga::{ y }` is fine — the name is the rule,
never the package, the kind, or the list.

**The layer model.** A name resolves through three lexical layers,
inner wins:

1. **local** — the fn body (its params and locals); shadowing is
   legal inside a body and is nobody else's business;
2. **file scope** — the file's own module-scope declarations plus the
   bindings its `use` lines wrote. This is the layer the one-name law
   governs: uniqueness exactly where names meet;
3. **ambient** — the engine's own ambient names (the primitives'
   vocabulary; the gated builtin surface described below). The
   fallback layer: shadowable, never colliding — `fn panic` in your
   file is legal, and a call spells yours (the gated builtin `panic`
   never competes: it rides the `use` line or it is a miss).

**Siblings never meet — across kinds.** The law is per FILE (module ↔
file is 1:1): a fn in one sibling beside a struct in the other, two
module `const`s of one name, or a `mod NAME;` edge beside a sibling's
decl — all legal, each file resolving its own. Two of the SAME kind
still refuse across siblings — two fns, or two types, of one name
(the two exceptions spelled out below). Cross-module access stays
explicit: qualified paths (`a::Foo`) or use bindings in the importing
file. The miss hints point at the `use` fix:

```text
`Foo` is declared in module `math` (math/mod.rut) — bind it with `use math::{ Foo }` (or qualify: `math::Foo`)
```

**Not in the law.** Everything with its own narrower scope keeps its
own checks, unchanged: enum variants, fields, body methods
(type-scoped), and params/locals (fn-scoped).

**Two same-kind refusals across modules.** A package's fn table and
its type table are each keyed by name, so two sibling modules cannot
both declare a fn — or a type — of one name today; the refusal cites
the first spelling's module. Two `fn`s of one name in different
modules: ``duplicate fn `f` — already declared in module `a```. Two
types of one name in different modules: ``duplicate type name `T` —
already declared in module `a```. A fn and a type of one name across
sibling modules is legal — the collision the old precedence rule used
to arbitrate cannot even spell.

**`offer fn` by name.** The host calls offer fns BY NAME, so a
program may spell many differently-named offer fns (a dispatcher's
surface; the run lane picks with `--offer`, and without the flag
several offer fns refuse to guess). What may not repeat is a NAME: two
sibling modules both spelling `offer fn main` refuse at the second —
the ambiguity the offer gate owns.

**`pub use` — the re-export.** A use may carry the `pub` prefix, with
the same scoped forms every declaration takes:

```rut
pub use util::{ helper, Widget };    // both names surface through THIS module
pub(pkg) use util::{ scoped };       // package-wide, no further
use util::{ hidden };                // a private import — nothing joins the surface
```

The prefix turns the import into a **re-export edge**: the imported
names join the module's public surface as if declared there, each
carrying the use's visibility — `pub` crosses packages,
`pub(pkg)`/`pub(super)` cross per the scoped law, and a private `use`
imports only (nothing joins the surface; consumers never see it).
Consequences:

- **The leaf gate reads the row.** A consumer importing the module may
  spell a re-exported name like any of its `pub` names — `use
  mid::{ helper }` names a name `mid` *did* declare — while the same
  name behind a private `use` stays the unknown import it always was.
- **A dependency's name may ride the edge.** `pub use` of a dep's
  name is a re-export edge, not a private import: the name surfaces
  through the re-exporting module, so a consumer validates its import
  against *that* module — the deeper package stays an implementation
  detail of the exporter. The exporter's compiled exports carry the
  re-export as an **export row** whose origin is the declaring package:
  a fn, generic fn, type (struct), enum, interface, or const re-export
  binds through it like any of the exporter's own `pub`
  names, and a chain of re-exports collapses to the original declaration.
  A module `const` rides the same edge — the row lands on the
  re-exporting module's exports (builtin's `pub use codec::{ NAN }` is
  the shape; `use builtin::{ NAN }` resolves through it).
- **The editor reads the edge.** Re-exported names complete through
  the module (`use mid::{ ⏐` offers `helper`, the detail naming the
  edge), and the imported names carry the re-export visibility.

**`pub async fn` crosses packages.** A plain `pub async fn`
exports like any `pub fn`. The exporter materializes the sugar law's
export shape beside the woven body — a hidden start wrapper spelling
`fn f(p) -> Future<T>` that mints the frame — and the export row
carries the declared **answer** type. The consumer's `use` binds the
name, a call answers the closed `Future<answer>`, and `await` drives
it like any future: the wrapper mints the frame in the one compile that
knows its full layout, and the drive reaches the exporter's woven
body through the frame's yield slot exactly as a local call would.
The one gap is the **generic** async fn — the weave refuses generics,
no row materializes, and a use leaf naming one refuses at the use
line: `` `grab` is a generic `pub async fn` — generic async fns do
not cross packages yet ``.

The head may also name the **consumer's own package** — the
intra-package import. The package's own name resolves to its root
module, and a `mod` edge of its own tree resolves by walking from the
file the `use` is written in (the current module first, then the
ancestors — the same walk qualified positions take):

```rut
use imp::{ TodoList, Task };   // beside `mod imp;` — imp's pub names

mod imp;
```

In a package with no child module the own name is no use head: the
compiler refuses the line — name the declaration's module, or declare
the dependency.

The leaves obey the same laws every crossing does. Each must be a
declaration of the walked module, **visible from the importing file**:
a bare, private member of `imp` is not importable — `pub` or `pub(pkg)`
is (import is no visibility bypass). A module itself is not an import —
walk it (`use imp::grid::{ Cell }`, not `use imp::{ grid }`). And the
binding is per file, exactly like a dep use: a module needs its own
`use` line. One head must never answer as two things: a name that is
both a declared dep and an own module edge is a loud ambiguity —
rename one of the two.

The head itself is **declaration-scoped**: a package may `use` exactly
the heads its own manifest names — `deps` ∪ (`dev-deps`
when the package is the program root) ∪ `builtin`. Mounting stays
transitive (a dep's own `deps` still join the program's closure), but
a head that is mounted without being declared by *this* package is the
resolver's dedicated diagnostic, naming who pulled it in and the row
to add ([dependency kinds](dependency-kinds.md)).

The engine's own names split by the ambient-vocabulary law. The
**ambient** set is the name prelude — exactly the primitive items:
`intrinsic primitive str`/`bytes`/`opaque` and the integer and float
widths, with their member sets (`str::join`/`str::from_code`, the
numeric `wrapping_*`/`saturating_*`/`checked_*` rows included): no
`use` is needed for them. `typeid T` and `str(x)` are compiler syntax
folded before name resolution — not prelude names. Everything a
program *calls* is `builtin`'s `pub` surface and resolves only through
`use builtin::{ .. }`: the gated names — `panic`,
the codec fns
(`encode_utf8`/`decode_utf8`/`decode_utf8_lossy`) — plus every opt-in
struct and the constant `NAN`: `StackTrace` (with
`StackTrace::capture()`), the disposal context `DisposalContext`, the
weak reference `Weak<T>`, and the async struct `Future<T>`.
`builtin` is the language's one engine-surface package,
auto-mounted into every package compile and reserved against user
packages, so its
names follow the same import law; the engine's weave never needs the
import, only source that spells one of the names does. The `[disposal]`
marker needs no import — the marker word
is the designation, not a name
([Host fns](host-fns.md)).
Package code (`flow`, `ink`, `json`, ...) mounts only through
`use`.

### Qualified positions

Inside one package, a declaration of another module is nameable where
a path is legal — a type annotation, a call, a field read — by
**qualified position**: `layout::Column`, `store::Source<str>`,
`widget::mk(3)`. The head resolves against the current module's scope,
then the module's ancestors up to the package root; positions never
take a *dep* package head — `use` statements are the only cross-package
door. `use` is also the intra-package import — a use head may be this
package's own name, or one of its `mod` edges (see
[Uses](#uses)) — so a cross-file name binds bare once imported;
positions stay spelling-free: `imp::grid::Cell` never needed an
import, and still spells. `::` is THE path separator — every
name-resolution path (use paths, qualified positions, enum members,
associated fns, dep module paths) spells its segments with
it; `.` is value access only (fields, instance methods, tuple indices
— see [Lexical structure](lexical-structure.md)). One separator, two
doors:

| form | spelling | door |
|---|---|---|
| use path | `use pkg::a::b::{ C }` | `::` — cross-package **and own-package module**, the import |
| qualified position | `a::b::C` / `a::b::f(..)` | `::` — intra-package, at the use site |

### Module-level `const`

A module constant is declared with `const`; `let` is a function-local
binding, so a module-scope `let` is a diagnostic naming the `const`
fix. Initializers must be **load-time literals** — this build accepts an
`Int`, `Float`, `Str`, or `Bool` literal and nothing else. An operator,
an enum member, a record literal, `[nil; n]`, `typeid T`, or any
call is refused:

```text
error: module `const` initializers must be load-time expressions — literals only in this build
```

```rut
const KIND_ADD: i64 = 1;                 // fine: an Int literal
const NAME: str = "app";                 // fine: a Str literal
```

There is no mutable module state: program state is constructed in
`main`, or held by the embedder and passed across the boundary. **No
user code runs at load.**

### Offer fns

The embedder loads a module and then explicitly calls an offer
function — `offer fn main` for a script; an offer fn is sync. `offer
fn` publishes a function to the *embedder*; `offer` is orthogonal to
visibility and does not combine with `pub`. Consequences of
declarations-only loading: no use side-effect ordering, no load-order
bugs, deterministic and cheap loads.

## Bindings: `let` and `const`

Mutability is the **default**. A `let` binding may be reassigned
(`x = e`), written through (`p.x = 3`, `xs[0] = 7`), and passed where a
writer is expected — including every method call: parameters are
mutable too, so `fn step(p: Point)` may write the caller's point, and
there is no `mut` parameter spelling to grant it.

- `let x = e;` — a **mutable binding**, the ordinary shape.
- `const x = e;` — the **opt-out**: a *const binding* refuses the
  binding's own reassignment, diagnosing
  ``cannot reassign `x` — a `const` binding is not reassignable``.

**The const opt-out is shallow — reassignment only.** It gates the one
operation that rebinds the name: `x = ...` on a const binding errors.
It is *not* deep immutability — writes through the binding stay legal,
so `p.x = 3` on a `const p` compiles and mutates the shared object,
exactly as on a `let`. Nothing in rut freezes a record; if you need a
value no one can write through, build a fresh one (a literal, or a
copy of the fields you need) rather than expecting `const` to guard it.

The const law owns bindings and members alike: the same keyword on a
struct field is the same shallow gate — a `const` field refuses its
own reassignment (``cannot reassign `P.x` — a `const` field is not
reassignable``, `P` the owner type), never the writes through it (see
[Const fields — the write gate](structs.md#const-fields--the-write-gate)).

Sharing is not gated at all: every non-primitive is a shared cell (see
[By-reference and nullable](by-reference-and-nullable.md)), writes are
visible through every handle, and a const binding shares like any
other — `const` is *about the name*, never a copy or a fence.

The same keyword at module scope declares the load-time constant (see
[Module-level `const`](#module-level-const)); there `const` is the
declaration head, and `let` is not a module-scope item.

> **Two meanings of "const".** This page's `const` is the *binding
> head*: inside a body, `const x = e;` is the shallow reassignment
> opt-out; at module scope, the same keyword declares the load-time
> constant. A dependency's module consts are ordinary load-time
> constants: a `use` names them (builtin's `use builtin::{ NAN }`), and a
> `pub use` of one is a re-export edge on the exporter's exports —
> there is no separate const spelling on a host row: constants live
> beside the rows as ordinary module consts, and a host row is a fn
> row ([Host fns](host-fns.md#the-surface-grammar)).

## Visibility

Modules form a tree per package (the package root is the root module
`mod.rut`; each declared child is a module file). Every declaration —
and every struct member — carries a visibility:

| Form | Meaning |
|---|---|
| `pub fn ..` | **public** — nameable by any rut module (other packages included) |
| `pub(pkg) fn ..` | visible everywhere inside this **package** (its whole module tree) |
| `pub(super) fn ..` | visible to the **parent module's subtree** only |
| *(unannotated)* | module-private — visible in this module and its descendants; **the default** |

- Unannotated = private to the declaring module *and its descendants*
  (a child module sees its ancestors' privates, never a sibling's).
- The paren forms `pub(mod)` / `pub(self)` are gone — a paren scope
  other than `super`/`pkg` is the ordinary `pub(..)` error.
- Applies uniformly: `const`, `enum`, `struct`, `interface`,
  `fn`, `type` aliases,
  the `mod` edge itself (`pub mod` opens the child's `pub` members
  to other packages; a plain `mod` keeps the child package-internal),
  and the `use` edge (`pub use` re-exports its imported names — see
  [Uses](#uses)).
  On a `struct` declaration it means the *type name* is visible.
- **Struct fields and methods take the same forms**: an unannotated
  field or method is module-private; `pub` (optionally scoped) exposes
  it. Field visibility is the seal on the record literal — a literal is
  legal only where every field is visible (see
  [Structs and records](structs.md)). **Body methods take the `pub`
  dial** — `pub fn` exports cross-module, plain `fn` is module-private —
  the same law inside a struct body. An enum has no methods at all (see
  [Structs and records](structs.md) and [Enums](enums.md)).
  Interface members take no `pub` at all — they are as visible as
  their interface; a type implements an interface by naming it on the
  type head, and the conformance proof requires each interface member's
  body method to be public (any `pub(..)` form; see
  [Interfaces and dispatch](interfaces.md)).
- Visibility is checked at compile time; it has no runtime
  representation. Only `pub` names enter a module's export table; a
  non-exported declaration is *known* inside its module but *nameable*
  nowhere else — which is how libraries hide implementation surfaces
  behind exported ones. Hiding stops at the checker's door: every
  non-generic fn body whose parameters are not interface-typed is
  type-checked even when nothing calls it. The two exclusions are by
  design — such a body compiles only where something calls it: a
  generic sync fn or method is monomorphized at its call sites (the
  call supplies the substitution), and a fn with an interface-typed
  parameter is specialized per call (the call supplies the
  parameter's concrete origin), so a never-called body of either is
  never checked. The generic arm's one refusal is on the async lane:
  a generic async fn is refused at its declaration, dead or called —
  the weave refuses generics there ([async](async.md)); a generic
  async method is instead simply never reached
  ([structs](structs.md)). Methods have no interface-typed-parameter
  exclusion — a non-generic sync method body is checked dead like any
  other.
