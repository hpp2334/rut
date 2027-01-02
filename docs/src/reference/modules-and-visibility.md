# Modules and visibility

Module scope contains **declarations only** — every statement lives
inside a function, and **loading a module executes nothing**. Visibility
is private by default, with package-scoped and exported forms for
libraries.

## Module structure

Allowed at module scope:

| Declaration | Spelling |
|---|---|
| import | `import { A, B } from "pkg";` / `import { a as b } from "…";` / `import * as ns from "pkg";` — an **import edge** (see [The edge](#the-edge)) |
| re-export | `export { A } from "…";` / `export(pkg) { A } from "…";` / `export * as ns from "…";` (see [Re-exports](#re-exports)) |
| binding | `const name: T = expr;` (also under `export`) |
| enum / struct / interface | `enum E { .. }`, `struct C { .. }`, `interface I { .. }` — a struct body declares its own fields and methods |
| function | `function f(..) { .. }`, `async function f(..) { .. }` |
| offer function | `offer function f(..) { .. }` |
| alias | `type X = A;` (see [Type aliases and union bounds](type-aliases.md)) |

`let` is a function-local binding; a module-scope `let` is a diagnostic
naming the `const` fix.

**Module-level `function` is capture-free.** A top-level function has no
enclosing locals to capture: the module `const`s it references are
compile-time constants (inlined at each use), and other top-level
functions are direct calls or canonical values — none of them is a
capture. Its value is therefore a plain function pointer — a
zero-capture closure object — and no capture cell is minted for it. A
closure expression (`function (..) { .. }`) nested inside it is still a
closure expression and captures its enclosing locals normally (see
[Functions, closures, and generics](functions-closures-generics.md) and
[Rc and identity](rc-identity.md)).

Anything else — calls, any statement — is a compile error:
*statements are not allowed at module scope — modules contain
declarations only*.

`host function` / `host async function` declarations are bodiless
signature rows a package-local provider artifact implements: any file of any package may
declare them beside ordinary source; `host` is the embedder's linkage,
never a second language mode. The engine's own surface is `builtin`,
whose `intrinsic` declarations the compiler implements. `intrinsic
primitive <boot> { .. }` is builtin's ambient boot vocabulary — a
top-level item in builtin's source, taking no visibility.

## The module set — a module is a file

A module is a **file**. Nothing declares a module: there is no `mod`
line and no declaration-versus-directory check — **a file joins the
package when an import edge names it**. The package's module set is
exactly the files its edges reach from the root barrel `src/index.rut`
([Project structure](project-structure.md)); a `.rut` file no edge
reaches is not in the package, and the pack door refuses it:

```text
pack: src/orphan.rut: nothing imports this module — import it (`import { .. } from "…"`) or delete it
```

(Anything outside the `src/` shell refuses too — rut code rides only
under `src/`.)

**Specifiers name files.** An own-package edge resolves its specifier
against the importing file's location:

| shape | meaning |
|---|---|
| `@`, `@/a/b/c` | from the package root (`src/`) — `@` alone is the root barrel |
| `./a`, `../a/c`, `./`, `../` | from the **importing file's directory** — `./` and `../` alone name that directory's and its parent's barrel |
| `ink`, `builtin` | a **dependency's barrel** (its `src/index.rut`) — a bare name is never a file |

A specifier's stem — the segments after the prefix — is probed in one
order: `{stem}.rut` first, then `{stem}/index.rut` (the directory's own
barrel). Neither exists, both exist, or a directory without its
`index.rut` is a loud error at the specifier's span, naming the shapes:

| outcome | diagnostic |
|---|---|
| neither exists | `` no `{stem}.rut` or `{stem}/index.rut` resolves `{spec}` `` |
| both exist | `` both `{stem}.rut` and `{stem}/index.rut` exist; the spelling is ambiguous — keep one `` |
| the directory exists without its barrel | `` `{stem}/` has no `index.rut` `` |
| climbs out of `src/` | `` `{spec}` leaves the package's `src/` — a dependency is imported by its name `` |
| a bare name that is no dependency | `` `{spec}` names a dependency — a bare specifier is a dependency's barrel, never a file `` |

A file no specifier names — however deep the directory nesting — never
joins the package. A module's identity is its **module path** under
`src/` (`index.rut`, `a/b.rut`, `a/b/index.rut`); the stem of that path
is its **name** (`""` at the root, `a/b` for both `a/b.rut` and
`a/b/index.rut`). Staged input carrying both spellings of one name is
refused by the graph gate, naming both module paths.

**Import cycles are refused.** A cycle between files is an error: the
edge that closes it diagnoses at its own specifier —

```text
cyclic import: `index.rut` is already being resolved
```

— and the loader's reachability walk refuses the same shape with the
same sentence (the file named is the one the back edge climbs to — the
root's own module path, `index.rut`, included). A **diamond** is not a
cycle: two files may both import `./util`, and `util` still joins the
package once. A **re-export** cycle is its own error
([Re-exports](#re-exports)), and a cycle between packages — a dep that
reaches its consumer — is refused the same way at the graph level:
``cyclic import: `{dep}` is already being compiled``.

## The edge

One declaration form moves names across files — the **edge**. `import`
is a private edge; `export … from` is a re-export:

| spelling | visibility | effect |
|---|---|---|
| `import { A } from "x"` | private | binds `A` in this file |
| `export { A } from "x"` | exported | binds `A` here AND re-exports it — it crosses packages through this file's surface |
| `export(pkg) { A } from "x"` | package | binds `A` here; importable from the package's other files only |
| `export(pkg) * as x from "x"` | package | the namespace form of the same |

The named clause may alias — `import { a as b } from "x"` binds the
name **`b`** (the local name is what the file spells); `export { a as b
} from "x"` re-exports `a` under the name `b`.

**An edge is a top-level declaration.** Imports, exports and re-exports
happen at the top level of a file only — an edge inside a function body
is refused by the grammar with **one** diagnostic at the keyword, and
the body's other statements parse whole:

```text
`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body
```

"Inside a body" is any block: a function or method body, a loop or
`if` body, a lambda, an `async { .. }`. `export` at a statement head
gets its own sentence — `` `export` marks a top-level declaration —
exports and re-exports live at the top of a file, not inside a body ``
— and an edge spelled inside a struct body is refused with the same
sentences (a struct body declares fields and methods). There is no
local import: a name a function needs is bound at the file's top level,
where every other name of the file binds.

**Every leaf must bind — at the edge's line.** Validation is total and
it happens where the edge was written, before any body compiles: a leaf
that binds nothing in its own file is a hard error there. A name the
target declares but does not export names the fix on the exporter's
side:

```text
`helper` is not exported by `util/index.rut` — mark it `export(pkg)` there
```

A name the target never declares is the unknown import —

```text
`ink` has no `Nope` — unknown import
```

— not later, at a call site that might never be written. A dependency
binds through its compiled exports — the rows the dependency's own
compile published — so a name those exports never carried states the
bare law: `` `leaf` is not exported by `pkga` — nothing binds in this
file ``, and a name declared inside the dep but never re-exported by
its barrel names the gap: `` `leaf` is not exported by `pkga` — it is
declared in `pkga`'s `util/index.rut` but `pkga`'s `index.rut` does not
re-export it ``. The rows carry the field dial too — every carried
struct field stamps its visibility — so a member access on a dep struct
gates from the carried rows, exactly as source does: only a `public`
field crosses the package line — `public(pkg)` stops at the package
boundary — and anything stricter refuses, naming the origin package —
`` `Box.v` — `v` is private to package `dep` — declare it `public` to
cross ``. An unreferenced import name is a lint, not an error.

**rut is fully statically typed:** the compiler resolves every imported
name and knows from usage whether it lands in type position (`Column`
in an annotation) or value position (`Logger::new(..)`), so there is
nothing for the user to annotate.

## Namespaces

The namespace clause imports a **module's export surface**:

```rut
import * as layout from "@/layout";      // a module of this package
import { math } from "builtin";          // a dep's namespace, by name
```

`layout` binds the target file's exported names and is reached only as
a **path head**: `layout::Column`, `layout::mk(3)`. A namespace is not
a value — it cannot be passed, stored, or returned; spelling it
anywhere but a path head is the ordinary unresolved-name error, and
importing a module as a flat leaf (`import { layout } from "…"` when
`layout` is a namespace row) binds nothing.

A surface nests only through namespace re-exports: `export * as grid
from "./grid";` spelled inside `layout/index.rut` makes
`layout::grid::Cell` legal. A member the target did not export refuses
at the use site — `` `layout.span` — `span` is not exported by
`layout/index.rut` ``.

A dependency's nested namespaces reach a consumer **by name through the
barrel** — never as a path head spelled from the dep's name (a package
name at a path head is the resolver's dedicated diagnostic:

```text
`builtin` is a package — import it first: `import * as builtin from "builtin"`
```

— the bare name imports its surface, then the namespace rides it:
`import { math } from "builtin"; math::PI`).

## Re-exports

`export … from` turns the edge into a **re-export**: the imported names
join the file's exported surface as if declared there, each carrying
the edge's visibility — `export` crosses packages, `export(pkg)` stops
at the package line, and a plain `import` re-exports nothing
(consumers never see it).

- **The leaf gate reads the row.** A consumer importing this file may
  spell a re-exported name like any of its exported names — `import {
  helper } from "mid"` names a name `mid` *did* re-export — while the
  same name behind a private `import` stays the unknown import it
  always was.
- **A dependency's name may ride the edge.** `export { A } from "dep"`
  re-exports a dep's name: the name surfaces through the re-exporting
  file, so a consumer validates its import against *that* file's
  surface — the deeper package stays an implementation detail of the
  exporter. The exporter's compiled exports carry the re-export as an
  **export row** whose origin is the declaring package: a function,
  generic function, type (struct), enum, interface, or const
  re-export binds through it like any of the exporter's own exported
  names, and a chain of re-exports collapses to the original
  declaration. A module constant rides the same edge only when its
  type is `float64` and its value is a float — the row lands on the
  re-exporting file's exports (builtin's `export { NAN } from
  "@/codec"` is the shape; `import { NAN } from "builtin"` resolves
  through it). Every other module const is package-local: re-exporting
  one across packages is refused at the re-export edge with the one
  const-crossing diagnostic —
  `` `MAX` is a module const — it does not cross packages; only an `float64` float module const crosses — bind it inside its own package or expose it through a function ``.
- **A namespace may ride the edge.** `export * as ns from "./ns"`
  publishes the namespace itself (see [Namespaces](#namespaces)); a
  cross-package re-export of a dep's namespace carries its origin with
  it.
- **The editor reads the edge.** Re-exported names complete through
  the file (`import { ⏐ } from "mid"` offers `helper`, the detail
  naming the edge), and the imported names carry the re-export
  visibility.
- **A re-export cycle is refused.** A file that re-exports a name
  through a chain that leads back to itself is the error

  ```text
  cyclic re-export — `NAN` re-exports itself through codec/index.rut → index.rut
  ```

  — the re-export law's own refusal, distinct from the import-cycle
  check above.

**`export async function` crosses packages.** An exported async
function exports like any exported function: the export row IS the
body — its function id and its declared `Future<T>` type. The
consumer's `import` binds the name, a call is an ordinary
cross-package direct wasm call whose answer is `Future<T>` (the exported
body mints the future), and `await` drives it like any future. Generic
async functions cross too — the owner's template is typechecked once,
and a consumer's specialization is lowered from that template where the
call site asks for it ([Templates and specialization](compiler.md#templates-and-specialization)).

## Own-package edges

The edge is also the intra-package import — an own-package specifier
(`@/…`, `./…`, `../…`) names a file of the same package:

```rut
import { TodoList, Task } from "@/imp";   // imp's exported names
import * as imp from "@/imp";             // or walk the file's namespace
```

Each file spells its own edges: the binding an import creates is
visible in the file that wrote it and nowhere else — every file of a
multi-file package imports what it needs, the root's imports never feed
a child's file, and a sibling's never feeds its sibling's. Beyond the
engine's own names ([The engine's
names](#the-engines-names-builtin)), a bare name resolves in a file iff
that file's own edge bound it, and a miss at the call site says exactly
which fix applies — the name is declared in another file of the
package:

```text
`Foo` is declared in `math/index.rut` — import it: `import { Foo } from "@/math"`
```

— or the name rides another file's import:

```text
`fetch` is bound by an `import` in index.rut — write the `import` in this file
```

— or the name is a mounted export no edge spells at all:

```text
`dup` is not bound — no `import` names it
```

The leaves obey the same laws every crossing does. Each must be a
declaration of the target file, **exported** (`export` or
`export(pkg)`): a private declaration of `imp` is not importable —
import is no visibility bypass, and the miss names the file's privacy —

```text
`helper` is not exported by `imp/index.rut` — mark it `export(pkg)` there
```

(behind the edge that names it; the exporter-side spelling of the same
gate is the not-exported row quoted above). A namespace is not a flat
leaf — reach its members through it (`imp::grid::Cell` after `import *
as imp from "@/imp"`, not `import { grid } from "@/imp"`).

## The name laws

**One name, one leaf, per file.** The name law is NAME-level, not
package-level, and it covers every module-scope binding — not just
import leaves. A file's scope binds each name at most once, by a
declaration of any kind (struct, enum, interface, alias, function,
module `const`) or by an import leaf; the SECOND spelling of a name in
the same file errors, citing the first:

```text
struct Widget { }       // fine
function Widget() { }   // ERROR: duplicate name `Widget` — the struct already declares it in this file
```

```text
import { x } from "pkga";
import { x } from "pkgb";
// duplicate name `x` — `import { x } from "pkga"` (index.rut) already binds it in this file
```

`import { x } from "pkga"; import { y } from "pkga"` is fine — the name
is the rule, never the package, the kind, or the list.

**The layer model.** A name resolves through three lexical layers,
inner wins:

1. **local** — the function body (its params and locals), scoped in
   lexical blocks: a same-block `let` may shadow an earlier local, a
   local may shadow a parameter, and an `if`/`when` arm or a loop header
   may shadow an outer name. Local shadowing is legal inside a body and
   is nobody else's business;
2. **file scope** — the file's own module-scope declarations plus the
   bindings its import edges wrote. This is the layer the one-name law
   governs: uniqueness exactly where names meet;
3. **ambient** — the engine's own ambient names (the primitives'
   vocabulary; the gated builtin surface described below). The
   fallback layer: shadowable, never colliding — `function panic() { .. }`
   in your file is legal, and a call spells yours (the gated builtin
   `panic` never competes: it rides the import edge or it is a miss).

**Declaration names are a separate namespace.** The one-name law above is
file-scope. Inside one declaration, the declaration's own name list is a
namespace where each identifier appears at most once: generic parameters,
parameters, struct fields, enum variants, and struct/interface methods. A
repeated name is rejected at the declaration, at the second occurrence,
before any member table is built, with the
`` duplicate <kind> `<name>` on `<owner>` `` message family —
`` duplicate field `a` on `S` ``,
`` duplicate method `f` on `I` ``, `` duplicate parameter `a` on `f` ``,
`` duplicate generic parameter `T` on `f` ``,
`` duplicate enum variant `A` on `E` `` (a method's owner is
`<Type>.<method>`; a lambda's is `lambda`). Local shadowing inside a body
is not a declaration duplicate: the local layer above stays unconstrained.

**Files never meet — across kinds.** The law is per FILE: a function in
one file beside a struct in another, two module `const`s of one name in
two files — all legal, each file resolving its own. Two of the SAME
kind still refuse across files — two functions, or two types, of one
name (the two exceptions spelled out below). Cross-file access stays
explicit: namespaces (`imp::Foo`) or import edges in the importing
file.

**Two same-kind refusals across files.** A package's function table and
its type table are each keyed by name, so two files cannot both declare
a function — or a type — of one name; the refusal cites the first
spelling's file. Two functions of one name in different files:
``duplicate function `f` — already declared in module `a` (a/index.rut)``.
Two types of one name in different files: ``duplicate type name `T` —
already declared in module `a` (a/index.rut)``. A function and a type
of one name across files is legal.

**`offer function` by name.** The host calls offer functions BY NAME,
so a program may spell many differently-named offer functions (a
dispatcher's surface; the run lane picks with `--offer`, and without
the flag several offer functions refuse to guess). What may not repeat
is a NAME: two files both spelling `offer function main` refuse at the
second — ``duplicate `offer function` `main` — the offer function in
module `` (index.rut) already spells it; the host calls offer functions
by name``.

## The engine's names (builtin)

The engine's own names split by the ambient-vocabulary law. The
**ambient** set is the name prelude — exactly the primitive items:
`intrinsic primitive string`/`bytes`/`opaque` and the integer and float
widths, with their member sets (`string::join`/`string::from_code`, the
numeric `wrapping_*`/`saturating_*`/`checked_*` rows included): no
import is needed for them. `__builtin_typeof T` and `string(x)` are compiler syntax
folded before name resolution — not prelude names. Everything a
program *calls* is `builtin`'s exported surface and resolves only
through an edge from `"builtin"`: the gated names — `panic`, the codec
functions (`encode_utf8`/`decode_utf8`/`decode_utf8_lossy`) — plus
every opt-in struct and the constant `NAN`: `StackTrace` (with
`StackTrace::capture()`), the weak reference `Weak<T>`, the engine's
`Future<T>`, and the typed async surface (`LaunchedFutureHandle`,
`launch_future`, `sleep`, `Either2`, `select2`, `select_all`,
`Completer`, `completer`).

`builtin` is the language's one engine-surface package, auto-mounted
into every package compile and reserved against user packages, so its
names follow the same import law; the engine never needs the
import, only source that spells one of the names does. Its root barrel
carries **namespace rows** for its own modules — `math`, `reflect`,
`stacktrace`, `weak`, `future`, `codec`, `ty` — imported by name
(`import { math } from "builtin"`, reached as `math::PI`), beside
its flat re-exports (`import { panic, NAN } from "builtin"`).

The reflection surface is additionally **capability-gated**: the
namespace row IS the gated spelling, and a package that never declared
`builtin: { reflect: true }` in its manifest is refused at the edge and
at every qualified use —

```text
`builtin`'s `reflect` is gated — declare `builtin: { reflect: true }` in rut.jsonc
```

— the declaration does not travel: a consumer of a package that uses
reflection spells its own row when it uses the doors itself
([reflection](reflect.md)). Package code (`flow`, `ink`, `json`, ...)
mounts only through an edge from its name.

## Paths: `::` and `.`

`::` is THE path separator — every name-resolution path (namespace
heads, enum members, associated functions, struct methods) spells its
segments with it; `.` is value access only (fields, instance methods,
tuple indices — see [Lexical
structure](lexical-structure.md)). One separator, two doors:

| form | spelling | door |
|---|---|---|
| namespace head | `layout::Column` / `layout::mk(..)` | `::` — a file's imported namespace, reached as a path head |
| type member | `Light::Green` / `Rect::new(..)` | `::` — enum members, associated functions |

A path never spells `.`; a value access never spells `::`. Namespaces
never nest except through re-exports (above), and no path head names a
package ([Namespaces](#namespaces)).

### Module-level `const`

A module constant is declared with `const`; `let` is a function-local
binding, so a module-scope `let` is a diagnostic naming the `const`
fix. Initializers must be **load-time literals** — this build accepts an
`Int`, `Float`, `Str` (plain or raw; a raw string is an ordinary `Str`
literal), or `Bool` literal and nothing else; a `-`-signed `Float`
literal (`-1.5`, `-inf`, `-0.0`) is accepted as its exact bit-level
negation. Any other operator, an enum member, a record or array
literal, `[nil; n]`, `__builtin_typeof T`, or any call is refused:

```text
error: module `const` initializers must be load-time expressions — literals only in this build
```

```rut
const KIND_ADD: int64 = 1;                 // fine: an Int literal
const NAME: string = "app";                 // fine: a Str literal
const BANNER: string = r"a\b";              // fine: a raw string is a Str literal
```

There is no mutable module state: program state is constructed in
`main`, or held by the embedder and passed across the boundary. **No
user code runs at load.**

### Offer functions

The embedder loads a module and then explicitly calls an offer
function — `offer function main` for a script; an offer function is
sync. `offer` publishes a function to the *embedder*; `offer` is
orthogonal to visibility and does not combine with `export` (the host
calls offer functions by name, not through export rows). Consequences
of declarations-only loading: no import side-effect ordering, no
load-order bugs, deterministic and cheap loads.

## Bindings: `let` and `const`

Mutability is the **default**. A `let` binding may be reassigned
(`x = e`), written through (`p.x = 3`, `xs[0] = 7`), and passed where a
writer is expected — including every method call: parameters are
mutable too, so `function step(p: Point)` may write the caller's point, and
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
> constant. A dependency's module consts cross packages only when the
> type is `float64` and the value is a float: an import names one
> (builtin's `import { NAN } from "builtin"`), and a re-export of one is
> an export row on the exporter's exports. Every other module const is
> package-local — bind it inside its own package or expose it through a
> function, or the import/re-export edge refuses it with
> `` `MAX` is a module const — it does not cross packages; only an `float64` float module const crosses — bind it inside its own package or expose it through a function ``.
> There is no separate const spelling on a host row:
> constants live beside the rows as ordinary module consts, and a host
> row is a function row ([Host
> functions](host-fns.md#the-surface-grammar)).

## Visibility

Visibility is **three flat tiers** — no tree, no relative scopes. Items
spell `export`; struct members keep their own dial, spelled `public`:

| tier | item spelling | member spelling | meaning |
|---|---|---|---|
| exported | `export function ..` | `public function ..` | crosses packages (export rows) |
| package | `export(pkg) function ..` | `public(pkg) function ..` | visible in every file of this package |
| private | *(unannotated)* | *(unannotated)* | visible in the declaring **file** only — **the default** |

- Unannotated = private to the declaring **file**. Files are flat:
  there are no ancestors and no descendants, so nothing "sees its
  parent's privates" — a name private to one file is nameable nowhere
  else, and two files of one package share exactly what they spell
  `export(pkg)` or import from each other.
- The paren scope is `pkg` or nothing: `export(super)` /
  `public(super)` do not exist — ``expected `pkg` in export(..)`` /
  ``expected `pkg` in public(..)``.
- The item dial applies uniformly to `const`, `enum`, `struct`,
  `interface`, `function`, `type` aliases, and the import edge itself
  (`export … from` is the re-export spelling — see
  [Re-exports](#re-exports)). `public` is a **member** modifier only:
  at a module-item head or a statement head it is refused, naming
  `export` — `` `public` marks a struct member — a top-level
  declaration is exported with `export` `` — and `export` at a member
  position is refused the same way, naming `public`.
- **Struct fields and methods take the member dial**: an unannotated
  field or method is private to the file; `public` (optionally
  `public(pkg)`) exposes it. Field visibility is the seal on the
  record literal — a literal is legal only where every field is
  visible (see [Structs and records](structs.md)). Body methods take
  the same dial — `public function` exports cross-file and
  cross-package with the type, plain `function` stays private to the
  file — the same law inside a struct body. An enum has no methods at
  all (see [Structs and records](structs.md) and [Enums](enums.md)).
  Interface members take no dial at all — they are as visible as their
  interface; a type implements an interface by naming it on the type
  head (`struct P implement Shape`), and the conformance proof requires
  each interface member's body method to be public (any `public(..)`
  form; see [Interfaces and dispatch](interfaces.md)).
- Visibility is checked at compile time; it has no runtime
  representation. Only exported names enter a file's export table; a
  non-exported declaration is *known* inside its file but *nameable*
  nowhere else — which is how libraries hide implementation surfaces
  behind exported ones. Hiding stops at the checker's door: every
  non-generic function body whose parameters are not interface-typed is
  type-checked even when nothing calls it. The two exclusions are by
  design — such a body compiles only where something calls it: a
  generic sync function or method is monomorphized at its call sites (the
  call supplies the substitution), and a function with an
  interface-typed parameter is specialized per call (the call supplies
  the parameter's concrete origin), so a never-called body of either is
  never checked. A generic async function is no exception — its body is
  typechecked once in its owner as a template, and each specialization
  is lowered from that template into the program once per instantiation;
  the Linker keeps one body per key program-wide
  ([async](async.md)); a generic async method is instead simply never
  reached
  ([structs](structs.md)). Methods have no interface-typed-parameter
  exclusion — a non-generic sync method body is checked dead like any
  other.
