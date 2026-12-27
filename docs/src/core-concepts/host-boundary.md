# The host boundary

rut exists to be embedded. The host — a Rust program — owns a VM,
declares its API once in rut source, binds the implementations with
typed Rust closures, and drives everything. The design rule for the
whole boundary: **the type system does the checking, not your bridge
code.** There is no argument re-parsing, no `as number`, no
"trust-me" coercion — a value crossing either direction is checked
against a reified runtime type, and a mismatch is a loud error naming
both sides.

## The embedding model

```rust
// the rows offer as an ordinary pkg — source composed through the
// builder (host rows are source rows)
let gfx = rut_driver::Pkg::builder("gfx", GFX_SRC).build();

// the bodies register at structured source locators: (module_path, leaf)
// with the exact module path under src/ — never a "pkg::name" string
let mut pkg = rut_vm::HostPkg::new("gfx");
rut_vm::pkg_fn!(pkg, ("index.rut", "newCanvas"), (i32, i32) -> Opaque<Canvas>,
    |_vm, w: i32, h: i32| Ok(Canvas::new(w, h)));

// one chain composes and compiles; .compile() builds the HostPlan,
// resolves the locators against the mounted package's Spec/ModuleTree,
// and installs the bodies; the boot join (at .build()) proves every
// declared row has a bound HostBindingId — BEFORE any script runs
let world = rut_driver::Bundle::builder()
    .root("app")                    // the entry package's name
    .pkg(app)                       // the program pkg (source elided)
    .pkg(gfx.clone())               // the host-row pkg it mounts
    .build();

let compiled = rut_driver::Session::builder()
    .bundle(world)
    .host(pkg.build())
    .build()
    .compile()?;

let mut vm = Vm::new_from_compiled(compiled)?.limits(limits).build()?;
vm.call::<_, ()>("main", ())?;      // an offer function
vm.run_until_idle(rut_vm::interp::Wait::Block)?;   // idle or trap
```

The driver's `HostPlan` carries the compiler's `HostKey { spec, module,
name } → HostBindingId` map plus the locator index; a host binding can
also target an explicit package key with `.host_for(HostOffer::new(spec,
pkg))`, and a raw registry lane takes the dense `HostBindingId` from
the plan (`plan.binding_id("gfx", "index.rut", "newCanvas")`).

The program value is always source — composed in code, or parsed from a
packed source zip through the one wire door,
`rut_driver::Bundle::parse`
([the source zip](../reference/source-zip.md)).

The package's source spells the rows in rut — the same tree any
package has:

```rut
// gfx/src/index.rut
export host function newCanvas(w: i32, h: i32) -> opaque;
export host function circle(h: opaque, x: f32, y: f32, r: f32) -> nil;
```

and the load-time contract rejects three wiring bugs as panics — an
embedder mistake, never a script diagnostic: a declared row with no
binding, a binding with no declaration, and signature drift. A locator
that matches no mounted row (or a package whose bodies never mounted)
stays in an inert table, never silently binding to another package.
"Offer what you bind": an embedder that offers a package declares its
rows and must bind them.

## The crossing set

What may cross is a **compile-time property of the surface**, not a
runtime negotiation:

- **Parameters and returns**: every leaf a crossing element — the
  primitives, `str`, `bytes`, and `opaque` — with `?` one level deep
  over an element or a whole tuple, and tuples of 1..=8 elements.
  `Option<i32>`, `Option<String>`, `Option<(i32, str)>`, `(f64, f64)`
  — the Rust shape IS the contract, both directions.
- **Tuples** cross field by field, which makes the error convention —
  `(value, err)` — a first-struct offer answer. The two channels stay
  distinct by law: a *returned* `err` is data the host reads and acts
  on; a *panic* is drift and arrives on the trap channel, never filling
  an err field.

Everything else — user structs, arrays, interface-typed values,
closures — stays inside the VM. A declaration that violates the set is
a compile error at the declaration, not a failed call at 2 a.m. A
polymorphic crossing seals its value in an erasure box
(`opaque(v)` at the call, `opaque::downcast<T>` after), checked, never
silent — see [reified types](reified-types.md).

## The currency is typed Rust

On the Rust side the boundary speaks ordinary Rust types. Each type
declares the rut type it binds against and converts checked:

- **Borrow, don't copy.** `&str` and `&[u8]` parameters read the VM's
  buffers zero-copy. The borrow is call-scoped — the type system makes
  smuggling it past the return a compile error.
- **Copy on purpose.** Owned `String`/`Vec<u8>` parameters are the
  explicit "I keep this data" choice.
- **`Opaque<T>`** is the typed view of a host handle: an 8-byte store
  handle the host holds and passes back; the payload stays host-owned
  (`Box<dyn Any>` plus an optional finalize hook).

**Borrow guards** make the zero-copy views safe while script runs: a
borrowed object is flagged, and script-side mutation through a
re-entrant call traps with `borrowed by host` instead of racing. Guards
clear on return. This is sound forever because the heap never moves
objects (see [memory](memory.md)).

## Wrapping host state: wrapper structs

`opaque` carries the native handle and a rut struct wraps it — the
wrapper struct is the ONE native-record shape, ordinary source the
compiler can see and optimize around:

```rut
struct Canvas {
    h: opaque;
    function circle(self, x: f32, y: f32, r: f32) -> nil {
        canvas_circle(self.h, x, y, r);
    }
    function hits(self) -> i32 { return canvas_hits(self.h); }
}
```

Every method is exactly one host call — the same crossing any direct
row would have paid — but the wrapper can also carry body methods,
validation, and convenience the native side never needed to know about.
The payoff for keeping the boundary this small: host resources die
deterministically. When the wrapper's last reference goes, the handle's
refcount hits zero and the payload's Rust `Drop` runs *at that point* —
sockets and textures close on script schedule, not at some future
collection.

## Host functions are rows, bound by dense id

The linked program's function table is one dense `Vec<Func>`:
`Func::Rut(FuncCode)` for rut bytecode and `Func::Host(HostFuncCode {
binding, label, params, ret })` for every host row. The compiler
identifies a host row by its structured `HostKey { spec, module, name }`
(kept compiler-side, never in the IR/VM); the Linker maps it once to a
dense `HostBindingId` in `Func::Host.binding`, and `label` is
display-only (`pkg:leaf`, `pkg:module:leaf`, `builtin:leaf`). Calls
compile to ordinary `Op::Call` of the row's dense function id; at boot
the join resolves each `HostBindingId` against the embedder's
`HostRegistry` once. There is no `FuncCode.host` string, no registration
key, and no `::` key formatting or splitting — a renamed Rust locator
fails the install contract, never silently rebinds. The surface grammar
is small:

```rut
host function name(params) -> T;        // crossing value types; type params
                                  // cross as prepended u32 type ids
host async function name(params) -> T;  // the async twin — one row answering Future<T>
```

The engine's own surface does not sit outside that law: `builtin` is
one package of `intrinsic` declarations the compiler/engine implements.
Its host-backed rows — free `reflect_*` declarations and the
`StackTrace`/`Weak` members (`StackTrace::capture`, `Weak::new`,
`Weak::upgrade`, …) — lower as ordinary host rows under the one special
flat host pkg: `HostKey::builtin(spec, leaf)` = `(builtin Spec,
ModuleId(0), leaf)` with flat leaves (`reflect_type_name`,
`capture_stacktrace`, `trace_len`, `weak_new`, …), installed by
`HostPlan::install_engine` and marked as engine bindings. Compiler
inline/launcher rows (`panic`, codec, launcher) lower to inline ops /
`Op::CallNat` and mint no host row. Each of the structs (`StackTrace`,
`Weak<T>`, `DisposalContext`) declares no field: the compiler
synthesizes exactly one private `opaque` slot (field 0) into the
compiled type and the descriptor its exports carry, and the engine mints
the struct by its type name + slot 0. `Future<T>` is the engine's own
type kind instead — one cell the engine mints (`Op::MakeFuture` in the
body that spells the async block — a spelled `async { }` or an `async
function`'s desugared body — and the launcher natives) and `Op::Await`
consumes; its source declares no field and no constructor too. The
crossing set is the host row's law, and a struct never crosses. Builtin's
contracts are spellings on those source types — the `[disposal]` marker
and the intrinsic members — with no interface machinery behind them.
Async rows (`export host async function`) are declared like any row and
answer `Future<T>` (their `HostRow.ret` shape is `Shape::future(answer)`):
async is a type fact, not a row family — no async flag, no suffix rows —
and the embedder binds each with one `async` handler the engine drives;
see [the async model](async-model.md).

## Re-entrancy, traps, budgets

- A native function receives a context that may call **back into rut**
  (`vm.call`) — nested calls run under the same budget on the same
  call stack, stacked directly above the host frame.
- Native code runs **outside the op budget**: the host is trusted to be
  fast, or to hand back a future instead of blocking. A trap raised
  inside a native function propagates to the host as an `Err(Trap)` with the
  native frame visible in the backtrace.
- Traps are catchable **only at the boundary** — script never catches
  one. That is what keeps panics loud and state uncorrupted.

## What was deliberately left out

No C ABI. There is no `register_struct`, no `size_of`, no pointer
mirroring of record layouts: records are slot arrays internal to the
VM, and a host sees them only through the checked crossing. The few
bytes you give up to the checked boundary buy the property that makes
embedding pleasant — every mismatch is a named, typed, load-time
diagnostic instead of a runtime mystery.

The full details live in the reference: [embedding and native
modules](../reference/embedding.md), [the value boundary and
borrows](../reference/value-boundary.md), and [host functions](../reference/host-fns.md).
