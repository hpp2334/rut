# Module binary and verification

The **compiler and VM value format** — `RUTC` — is a versioned,
deterministic, hash-stable serialization of a linked program. Encoder and
decoder live in `rut-ir/src/binary.rs`; this page is the layout, the
verification contract, and the constant-pool rules. It is **not a file
artifact**: no package ships it, no loader accepts it from disk, and it
is never a member of a [source zip](source-zip.md). It crosses a process
or a wasm boundary (the compiler→VM handoff), and the loader that runs
verification is [Loading and the embed loop](loading.md).

## Program shape

Everything the VM runs is one `Program`:

```rust
pub struct Program {
    pub name: String,               // module / program name
    pub scope: ScopeId,             // stable module scope (0 if unset)
    pub interner: Interner,         // every IdentId in the program
    pub exports: ModuleExports,        // the module's exports, for using modules
    pub inst_types: Vec<InstTy>,    // the instantiation ledger
    pub inst_fns: Vec<InstFn>,      //   — link unifies rows by key
    pub types: TypeTable,           // type descriptors, dense ids
    pub ifaces: Vec<IfaceDesc>,     // interface tables
    pub iface_slots: Vec<(u32, u32)>,   // global interface-member slots
    pub type_impls: Vec<(TypeId, u32)>, // declared (type, interface) pairs
    pub vtables: Vec<Vec<Option<u32>>>, // per type: slot -> func id
    pub disposal_impls: Vec<Option<u32>>, // per type: dispose fn id (historical field name; the marker is [disposal])
    pub consts: Vec<ConstVal>,      // the constant pool
    pub funcs: Vec<FuncCode>,       // the code ([Typed bytecode](typed-bytecode.md))
    pub entry_points: Vec<(IdentId, u32)>, // the entry fns — host-callable names
    pub templates: Vec<TemplateRow>,    // instantiation-independent bodies
    pub template_stubs: Vec<TemplateStub>, // bound-member stubs of the window
    pub template_first_fid: u32,    // the window's first func
    pub template_end_fid: u32,      // one past its last
}
```

The `ModuleExports` is the export record — functions, constants, types,
interface declarations, inherent-method rows, and the names `builtin`
publishes. It is how a *using* module binds a *used* module's members
at compile time, and it is part of the wire format too — the exports
section rides after `entry_points`, and decode validates every row
against the tables above it.

## Wire layout

The format is little-endian, everywhere — encoded words, hash inputs,
checksums. The first byte of a byte range is the least significant byte
of word 0; this is a law pinned by unit tests, not an accident of the
host.

```
offset  field
0       magic "RUTC"                      # 4 bytes
4       version: u32                      # VERSION = 35; refuses any other value
8       name: str
        name table: u32 count, then count × str
        types: u32 count, then per type { name: IdentId, kind }
        ifaces: u32 count, then per iface { name, methods[] }
        iface slots: u32 count, then (iface: u32, member: u32) pairs
        type impls: u32 count, then (type: u32, iface: u32) pairs
        vtables: u32 entries, then per entry { ty, [(slot, func)] }  # sparse
        disposal rows: u32 entries, then (ty, func) pairs            # sparse
        consts: u32 count, then tag + payload (below)
        funcs: u32 count, then per func (below)
        entry points: u32 count, then (name: IdentId, func: u32) pairs
        instantiation ledger: type rows, then fn identities   # below
        exports: funcs, consts, types + scope blocks + type
                 exports, interface decls, inherent-method rows,
                 the native rows   # below
        templates: window first fid, window end (exclusive), then
                 u32 count, then per row (below)   # template bodies ride the binary
```

- **Templates (instantiation-independent bodies)**: after the
  exports, the wire carries the template window — `template_first_fid`
  and `template_end_fid` (every func in `[first, end)` is
  template-derived; the end is WIRE, not implicit, because a compile
  that materializes consumer-served instantiations appends them AFTER
  the window — real ledger instantiations, not window entries), then one
  index row
  per exported generic decl: the kind tag (`0` free / `1` method), the
  bound name(s), the `#<param>` placeholder rows in declaration order,
  the bound interface names, and the fid of the placeholder-compiled
  body (the body itself rides `funcs`). The window's bound-member stubs
  ride beside the rows as `(fid, param placeholder, member name)`
  triples. Decode validates the window against the func table and every
  type id against the carried blocks; a consumer-spelled shape the
  program's ledger misses monomorphizes from these rows at link (see
  [The compiler pipeline](compiler.md) — instantiation independence).

- **Name table.** Names are interner ids everywhere — type names, field
  names, enum members, interface/method names, function names, entry
  points.
  The binary carries only the interner's *non-well-known tail*; the fixed
  well-known prefix (`self`, `nil`, the primitive members, the primitives,
  …) is implied by the format. Decoding rebuilds the interner, so a
  decoded program is self-contained; at link, each module's tail merges
  into the linked program's table with the same rebase the type ids get.
- **Type kinds** encode as a one-byte tag: nil, primitives, `str`,
  `bytes`, arrays, enums (member + value pairs), records (field table),
  interface objects, `opaque`, fn types, `?T`, trace, `Weak<T>`.
- **Const tags**: `0` i64, `1` f64, `2` bool, `4` str, `5` type id.
  Retired tags fail decode loudly rather than being reinterpreted.
- **Funcs** serialize in full: name, param/ret types (the
  one-signature law: a method's `params[0]` IS the receiver), capture
  count, the typed register table, both operand pools, the op
  stream, the span table, the parallel `(line, col)` position table, and
  the host-fn binding id when the function is a bodyless thunk.
- **Instantiation ledger**: the owner-anchored identity of every
  instantiation the program compiled — type rows `(owner, decl,
  arguments, type id)` first, then fn identities (the kind, the
  substitution values, and the local fn id). Instantiation is owned by
  the declaring package, and link unifies rows sharing a key into ONE
  program-wide row; a consumer resolves its requests against the linked
  program's ledger. Type exports carry their generic parameter lists
  beside this (see the exports below).
- **Exports**: the exports ride after `entry_points` —
  funcs (module rows spelled mod-qualified, with their async/host
  rows; v27 adds a `pub use` re-export row's DECLARING-unit scope tag
  for a fn and an owner tag for a generic fn / type, so the consumer
  binds the re-export like any of the exporter's own exports), consts,
  the
  carried type descriptors + scope blocks + type exports (generic
  exports carry their parameter names in order and their declared impl
  rows — interface-object rows the exporter could cross), interface
  declarations (`ExportedIface` — every module publishes the interfaces
  it declares, its members carrying the full signatures (the
  one-signature law: a receiver member's `params[0]` IS the receiver —
  the interface's own object type — plus the `async` flag; a consumer
  links them into one merged table), the
  inherent-method rows (the linkable-classes phase's one row per
  struct with methods), and the native rows with their ambient bits.
  The wire also carries the program's declared `type_impls` pairs —
  a type implements an interface only by being in that table, so the
  exports' impl rows and the linked table are the declaration, never
  an interface-registration side channel. Names are ids into the name table
  above; decode rejects any id its tables cannot resolve. The inherent
  method rows spell the full signature too — a receiver member's
  `params[0]` IS the receiver (the struct's self row, or the `#Self`
  placeholder for a generic).
- **Versioning policy**: the version `u32` must equal the toolchain's
  exactly — there is no migration or best-effort decode. A byte that
  changes observable behavior bumps the version; values from older
  compilers are refused with the standard version error.

## Determinism

Same AST + same dependency versions + same compiler version ⇒
byte-identical bytes. Serialization order is fixed (mount order, manifest
order, pool order), so program values are cacheable by content hash, two builds
diff to nothing, and a trace captured against one build can be restored
against a locally rebuilt one ([Diagnostics, traces, and
symbolication](diagnostics.md)).

## Symbolication data in the value

The symbolication data rides in every function: the `spans` table
(pc → byte offset) and the parallel `pos` table (pc → line/col). A build
that skips filling `pos` produces a program whose traces still capture and
render, degrading to pc-only text. Names ride the interner.

Both halves are format-legal encodings, not special cases: tail strings
are opaque to the format, and `0`/empty `pos` is a documented stripped
encoding — such a value decodes and verifies identically, no version bump
required. Because packages are shared as source, there is no shipped
stripped artifact to restore: a trace lacking names is symbolicated by
recompiling the same source deterministically
([Diagnostics, traces, and symbolication](diagnostics.md)).

## Type ids at rest and at link

Type ids are program-global in a linked binary only because **link**
already rebased them. At rest (per module, pre-link) ids are module-local;
the boot table — the fixed primitive prefix — is shared by
every module, and each module's remaining types append after it. Every
type id reachable from a type descriptor, interface signature, constant,
function signature, or op operand is remapped at link, and
`__builtin_typeof T` constants rebase with everything else.

The raw type-id values are `u32`, comparable, and unique per
*instantiated* type within a VM run: `[f32]` ≠ `[f64]`, `[?i32]` ≠ `[i32]` (the
element type is part of the identity), and `Point` = `Point`
across modules — identity is assigned at link
([Reified types and layout](reified-types.md)).

## Interface and vtable tables

- Interfaces serialize with their member signatures; interface ids
  merge by name at link — an interface imported in one module and
  declared in another is one interface, and every capability probe and
  itable slot lands on the same global table.
- Interface-member slots are a global table of `(iface, member)` pairs;
  vtables are per-type sparse maps slot → function id, merged at link.
  The slots a type fills follow its declarations — every declared
  `(type × interface)` pair fills its row, and the linker refuses a
  declared pair whose row is unfilled. The declared `type_impls` pairs
  remain the conformance truth (the reflection door reads them; see
  [Reified types and layout](reified-types.md)).

## Verification (load time)

Before any code executes, the verifier re-checks every function in the
binary:

| check | rule |
|---|---|
| register range | every register operand < the function's register-file size; `NOREG` legal only where an optional operand is defined |
| pool spans | every `(off, argc)` span lands inside its function's `argv` / `labels` pool |
| type operands | every type id names a row of the type table |
| jump targets | every `jmp`/`br`/`brtable` target is in range |
| call arity | call argument counts match the callee's declared signature |
| enum members | `EnumNew` member indices in range, target actually an enum |
| interface slots | `CallI` slot ids name a row of the global iface-slot table |
| host thunks | bodyless functions are skipped (nothing to verify) |

A failed verification is a **load error** naming the module and function —
`function name (#i): op @pc: message`. Corrupted values never execute.
Verification is structural: it re-establishes what the compiler enforced
at emit time, so a hand-corrupted or stale value fails here instead of
misbehaving at runtime.

## The constant pool and load-time expressions

Module-level `const` initializers must be **load-time literals** — the
checker accepts an `Int`, `Float`, `Str`, or `Bool` literal only:

```text
error: module `const` initializers must be load-time expressions — literals only in this build
```

An operator, an enum member, a record literal, an array literal,
or `[v; n]` is refused there; a call to a
user function is the same compile error — there is no deferred
evaluation. The literal that survives becomes a constant-pool entry at
emit.

`__builtin_typeof T`, wherever it is spelled (the engine package (`builtin`) only),
never executes: it folds to a constant from the type table. `debug` position folding and trace
symbolication are covered in
[Diagnostics, traces, and symbolication](diagnostics.md).

## What is not here

A `.d.rut` declaration surface does not produce a compiled program — it
has no bodies, so it compiles to a signature surface only
([Host fns and declaration files](host-fns.md)).

Nor is this format a thing a package publishes. A package is shared as
source — a directory or a [source zip](source-zip.md) — and the consumer
compiles it with its own toolchain. The format exists so a compiled
`Program` can cross a process or a wasm boundary; no loader reads it from
disk, and no source zip carries it.
