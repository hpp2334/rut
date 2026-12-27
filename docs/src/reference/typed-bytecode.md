# Typed bytecode

The compiler's output — and the VM's input — is **LIR**: a flat op stream
per function over typed registers. Every register has a static type
recorded in the function's signature, and the compiler is trusted to
keep every op inside its function
([Loading and the embed loop](loading.md#the-finished-program)). The op
definitions live in `rut-ir/src/ops/op.rs`; the VM that executes them in
[VM core](vm-core.md).

## Registers and functions

Registers are `u16` indices into the function's window on the VM's one
stack (`stack[base + r]`, one window per activation); a register file can
never reach `u16::MAX`, which is reserved as the `NOREG` sentinel for
optional single-register operands (a call destination, a native receiver).
The function table is dense and has two row kinds — a rut body or a
host row:

```rust
pub enum Func {
    Rut(FuncCode),
    Host(HostFuncCode),
}

pub struct FuncCode {
    pub name: Box<str>,        // the fn's display label
    pub params: Vec<TypeId>,   // methods: params[0] is the receiver
    pub ret: TypeId,
    pub n_captures: u32,       // closure environment size
    pub regs: Vec<TypeId>,     // the register file's static types
    pub argv: Vec<Reg>,        // operand pool (below)
    pub labels: Vec<Label>,    // branch-table pool (below)
    pub code: Vec<Op>,         // the stream
    pub spans: Vec<(u32, u32)>,// pc -> source byte offset
    pub pos: Vec<(u32, u32)>,  // pc -> (line, col), parallel to spans
}

pub struct HostFuncCode {
    pub binding: HostBindingId, // the dense runtime host-binding id
    pub label: Box<str>,        // display-only, never a lookup key
    pub params: Vec<TypeId>,    // the full parameter list
    pub ret: TypeId,
}
```

A host row owns no bytecode: no register file, operand pools, span or
position tables, and **no `host` string field** on `FuncCode`. Every
host row — a package's `host function`/`host async function`, a
host-backed engine intrinsic such as `reflect_*`, and a `StackTrace`/
`Weak` member — is one `Func::Host(HostFuncCode)`. `HostBindingId` is
an opaque dense `u32` newtype, the only host identity the IR/VM see:
the compiler keys a host row by its structured `HostKey { spec, module,
name }` and the Linker maps that key to the `HostBindingId` once; the
`label` is derived from the key for dumps and traces and is never
parsed as a lookup key ([Host functions](host-fns.md), [Embedding](embedding.md)).
Everything else that names a value — a type's, field's, or export
row's `Name` — is an id-plus-label pair: the id compares by equality,
the label speaks in dumps and traces.

## Operand pools

No op owns a heap allocation. The variadic operand lists — call
arguments, record/array/capture element registers, branch-table arms —
live in **per-function pools** (`FuncCode::argv` for register lists,
`FuncCode::labels` for branch targets; host rows have neither pool);
each op carries an `(off, argc)` span into its own function's pool.
Consequences:

- `Op` is a fixed **24 bytes** — pinned by a compile-time assert, with a
  never-constructed `Op::Pad` variant holding the reasoning. The natural
  16-byte stride measured +13% on the interpreter gate (op-stream loads
  aliasing register-file stores at power-of-two strides); 24 measures
  clean and stays far narrower than the pointer-carrying layout it
  replaced.
- Pools are append-only and **deduplicated at emission** — repeated
  argument shapes share one entry. The empty list is the span `(0, 0)`
  and is never stored. Optimizer rewrites re-intern on register remap;
  deleted ops orphan their entries, which is dead weight, not corruption.
- `argc` is `u16`: a list can name at most as many registers as the
  register file holds. The emitter rejects literals beyond that bound.
- **Method calls fold the receiver into the pool as `argv[0]`**, so the
  span *is* the callee's parameter list and one uniform copy loop
  transfers a frame — no special-cased slot zero. The one-signature
  law says the same on the wire: every signature spells the receiver
  as its first parameter, and there is one direct-call op.
- The pools are plain vectors addressed by `(off, argc)` spans; the
  compiler is trusted to keep every span inside its pool.

Scalar ops are one opcode per operation — the kind (int vs float) is in
the opcode and the width in a `prim` operand, resolved by the compiler.
The VM never consults the type table for arithmetic and there is no
runtime op selector.

## The op families

Representative ops (exact Rust names; the table below is the whole
machine):

| family | ops | notes |
|---|---|---|
| moves | `Mov`, `MovRef` | ref move retains new, releases old |
| constants | `Const` (pool), `ConstRaw` (folded scalar bits) | |
| int arithmetic | `AddI` `SubI` `MulI` `DivI` `ModI` (+`prim`) | `+ - * / %` trap on overflow / divide-by-zero |
| wrap arithmetic | `WAddI` `WSubI` `WMulI`, `WrapShlI` | the `wrapping_*`/`wrapping_shl` primitive methods, lowered inline |
| float arithmetic | `AddF` `SubF` `MulF` `DivF` `ModF` `NegF` | |
| int bitwise | `AndI` `OrI` `XorI` `ShlI` `ShrI` | shifts mask the count; overflow traps |
| compares | `EqI`…`GeI` (+`prim`), `EqF`…`GeF` | bools and codepoints ride the int slots |
| equality on refs | `StrCmp` (content), `ArrayCmp` (content), `RefEq` (cell identity — records included; the `== nil` guard), `OptCmp` (the optional compare — `nil` equals only `nil`, else the payload's law) | the `==` law's arms |
| control | `Jmp`, `Br`, `BrTable` | `BrTable` arms in the `labels` pool |
| calls | `Call`, `CallI`, `CallFn`, `CallNat`, `Ret` | see below |
| records | `NewCell`, `MakeRecord`, `GetF`, `SetF` | `MakeRecord` allocates + initializes every field in one op; field operands bake the field's `Repr` |
| ownership | `Own` (payload copy; `bytes::from`'s lowering) | opcode 90 (`OnDrop`) is retired — cell-death code is the `[disposal]` marker, dispatched by the release path, not an op ([the Rc heap](rc-heap.md)) |
| nullables | `MakeOpt` | `T -> ?T`: box into a one-slot cell (shares, never copies) |
| weak refs | `WeakNew`, `WeakUpgrade` | [Weak references](weak-refs.md) |
| arrays | `ArrNew` (zeroed), `ArrLit` (fixed), `ArrGet`/`ArrSet`, `ArrGetF`/`ArrSetF` (fused field+index) | bounds trap; `ArrGet`/`ArrSet`/`ArrGetF`/`ArrSetF` bake an `ElemRepr` — how the op's register meets one backing element: `Plain(Repr)`, or `OptValue(p)`/`OptRaw(p)` over a `[?p]` backing (the raw payload + nil-tag store); `ArrNew` bakes none — it is the zero-fill |
| maps | `MapNew` (with capacity), `MapEntries` (the `for..of` snapshot) | the map's type is an operand: an op carries its type, a native carries values |
| enums | `EnumNew` | immortal singleton cell per member |
| type machine | `Holds`, `Unbox`, `Box` | the box question, the guarded payload readback, the mint |
| closures | `MakeClosure` | `{ func, captures }`, captures in the pool |
| panics | `Panic`, `Assert` | |
| conversion | `Conv` | `i32(x)` etc.; narrowing traps when the value does not fit |
| strings | `StrCodeAt` | one codepoint read as `u32`, bounds trap |
| budgets | `LoopHead` | fuel-check back-edge marker at loop heads |

Call ops:

| op | meaning |
|---|---|
| `Call { func, argv, dst }` | the one direct call — free functions, struct methods (`a.m(..)` and the static spelling `A::m(a, ..)` alike: the receiver is `argv[0]` and arrives as the callee's `params[0]`), struct construction, closure entries, and host rows (`Func::Host`) |
| `CallI { slot, argv, dst }` | interface itable call — the only path for interface-typed receivers: always dynamic, even when the receiver's exact struct is statically known |
| `CallFn { fval, argv, dst }` | call through an `function`-typed value (closures: two consecutive registers, `{ fn_ptr, env }`) |
| `CallNat { nat, recv, argv, dst }` | internal native, `recv == NOREG` for free functions |

## Internal natives (`CallNat`)

Things rut spells with a **name** are natives, never ops. The fixed,
compiled-in table:

| native | spelling |
|---|---|
| `Str` | per-type formatting — the `f"..."` desugaring |
| `Concat` | `s.concat(parts...)` |
| `StrLen` / `ArrLen` | `s.len()` (codepoints) / array and bytes length |
| `StrJoin` | join an array of strings in one pass |
| `StrSlice` / `ArrSlice` | `slice(from, to)` — O(1) shares of the receiver's block, copied on first write ([String slicing and views](string-views.md)) |
| `BytesConcat` | `bytes.concat(a, b)` — the fresh owned join; both operands' window bytes copy out |
| `StrStartsWith` | the prefix test at the string's start, compared host-side; offset cases spell `slice(pos, len)` and test the window |
| `StrFromCode` | `str::from_code(n)` — one codepoint to `str` |

Engine host-backed rows are **not** `CallNat` natives: the `StackTrace`/
`Weak` members and free `reflect_*` declarations lower as ordinary
`Func::Host` rows under the flat builtin host pkg (`HostKey::builtin`
= `(builtin Spec, ModuleId(0), leaf)` — `capture_stacktrace`,
`trace_len`, `weak_new`, `reflect_type_name`, …) and ordinary
`Op::Call` ([Host functions](host-fns.md), [Diagnostics](diagnostics.md)).

Everything else rut spells with a name is a fused array native,
ordinary rut code (a struct's methods), or a host row (`Func::Host`).
There is no `strcat` op and no template op.

## What is not an op

An op exists for exactly one of three reasons:

1. **Nothing static.** What the type table answers is a constant, never an
   op: the type question (`is_same_type<T, U>()`, over
   `__builtin_typeof`'s folded ids) folds at compile time. An array's
   length is runtime state, so `.len()` is a fused native, not a
   constant. Hence no type-id op.
2. **Nothing polymorphic, nothing named.** An interface-typed receiver gets
   exactly one op (`CallI`) through its itable. Slice-view indexing and
   `len` are ordinary calls through the view's engine implement. The
   erasure primitive's names lower to primitives — the type-call
   `opaque(v)` to the
   `Box` op, `opaque::downcast<T>(o)` to the primitive's member code
   (below) — and both
   are ambient: no import gates them ([opaque — erasure and
   downcast](opaque.md)).
3. **Concrete memory + control + the type machine's box question.** Ops
   touch memory only through compile-time-known layouts (inline blocks,
   cells with known headers), plus control flow and calls — and the box
   question reification needs: `Holds` (does this box hold a `T`?) and
   `Unbox` (the payload, guarded).

**An op carries its type.** When the engine needs a type to execute an
operation, the type is an operand: `MapNew { ty }`, `MakeRecord { ty }`,
`Unbox { ty }`, `Holds { ty }`. A native never reads a type from a
register. The script never compares a runtime type id — the runtime
readback is the typed `Holds` question, and the type identity the script
sees is compile-time: `__builtin_typeof T` is a constant (the folded
ids, below).

### The type question's lowering

- `is_same_type<T, U>()` with both type arguments concrete: a constant
  — the checker folded it at the call, no op runs. Inside a body
  checked against its owner's `#<param>` placeholder rows the call
  rides the ordinary body, whose comparison stays a runtime compare
  until the concrete instantiation's ids replace the placeholders; a
  closed-union generic is enumerated per member in its owner's compile, where the
  fold is honest per member — the closed-union dispatch's shape (each
  member's body asks `is_same_type<T, U>()` for its own union arm).
- `opaque::downcast<T>(o)` (yielding `?T`): `Holds { ty: T }`; branch on
  the answer; the hit arm aliases the box itself as the `?T` — one
  `MovRef` retain, the box shares its inner cell and the `?T` auto-deref
  reads through it — and the miss arm is the null slot (nil). Nothing
  allocates on either branch, and no `Unbox` runs on the hit arm: the
  alias IS the recovery. The check is visible dataflow — the compiler
  CSEs repeated checks, hoists invariant ones, and folds a downcast
  chain over one cell into a single `Holds` + `BrTable`. The compiler
  always guards `Unbox` with the branch where it emits one; an unguarded
  one still verifies but traps on mismatch — the safety net, like a
  bounds check.

Statically-answered type questions never emit an op — the checker folded
them ([The compiler pipeline](compiler.md)).

## Async lowering

An async body compiles as an ordinary function; the async surface is
two ops and seven natives:

- `MakeFuture { dst, func, argv_off, argc }` — mint a **cold** future
  over the body `func`, the pooled argument registers its captured
  values; `dst`'s declared type is `Future<T>`, `T` the body's return
  type. The mint sits in the body that spells the async block — a
  spelled `async { }` or an `async function`'s desugared body.
- `Await { fut, dst }` — the await, ONE op: a settled future writes its
  answer into `dst`; otherwise the running task parks on the future's
  listener list and its call stack is stowed. No probe, no spill, no
  restore, no drop path.

The seven natives ride `Op::CallNat` as `builtin`'s package-private
launcher rows:
`launch`, `abort`, `sleep`, `race2`, `race_all`,
`completer`, `resolve`. The driving loop that wakes the parked stacks
is [VM core](vm-core.md)'s task scheduler; the surface semantics
are [Async and await](async.md).

## Budget hooks in the stream

The only budget artifacts in the op stream are `LoopHead` markers: loop
back-edges are natural pause points where fuel is accounted
([Resource limits and fuel](resource-limits.md)). Everything else — the
per-op fuel tick and the heap charge at every allocation — lives in the
interpreter loop, not in the code.
