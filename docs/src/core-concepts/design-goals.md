# Design goals

rut is a small, statically typed, embeddable scripting language with
Rust-flavored syntax, implemented in Rust. It is designed to be the
scripting layer of host applications — UI apps in particular — in the
role a JavaScript engine usually plays: a safe, hot-reloadable language
that drives the host's object graph.

The difference is structural, not cosmetic. In an embedded JS engine the
host's types are erased (`Element`, `Store` are empty interfaces; the
real types exist only in `.d.ts` files and get "recovered" by
convention), cancellation is emulated on top of promises, and every
value crossing the bridge is re-parsed and re-coerced by hand. rut is
built so those three problems cannot arise: **types are kept at
runtime**, **coroutines are compiled to stackless state machines**, and
**host values have deterministic lifetimes**.

## The pillars

**Fully static, reified types.** There is no dynamic typing and no
gradual typing. Every value's exact type is known to the compiler and
carried at runtime — type tests, checked erasure, and host-boundary
checks all read the same runtime truth. See [reified types and
layouts](reified-types.md).

**One semantic IR, one structured backend.** The compiler typechecks to
typed IR and emits **structured core wasm** — real `if`/`when`/`loop`/
`for`, direct calls, `call_indirect` through one shared funcref table,
and runtime imports. There is no interpreter loop and no threaded op
stream. Generics monomorphize and primitive buffers stay flat: an array
of `float32` is a packed `float32` buffer, not an array of boxed numbers.

**Everything is a value — with two honest regimes.** Primitives move by
value; every composite (`string`, `bytes`, records, arrays, interface objects,
erasure boxes) is a reference-counted cell whose handle copies in O(1).
Sharing is the default and visible; there is no hidden copying. See
[everything is a value](everything-is-a-value.md).

**Stackless coroutines.** Each async body is transformed into a named
heap state record plus a poll function; `await` saves the live values
into the state record and returns `PENDING`. There is no suspended
native/wasm stack, no promise, and no microtask queue. See [the async
model](async-model.md).

**Reference counting; no collector.** Objects die when their last
reference goes away, and memory teardown is deterministic and inline:
there is no user-defined death hook, no queue, and no guest drain.
Cells tear down at refcount zero (weak watchers nulled first, then the
iterative field worklist); resource cleanup is an ordinary explicit
method call at a knowable point, not "sometime at GC". Strong cycles
leak by design; weak references are the first-struct answer. See
[memory](memory.md).

**Two engines, the same guest artifact.** Native execution runs the
emitted core wasm module under **wasmtime JIT** (Cranelift by default)
with WASI 0.3 component hosts (`wasmtime-wasi` p3 + `wasmtime-wasi-http`
p3). Browser execution runs the same guest module plus the committed
`rut_runtime.wasm` artifact under **wasmi** inside the one `rut-wasm`
outer module. Both engines share one runtime glue contract, one ABI, one
host layer, and one provider protocol. See [the execution engine](the-engine.md)
and [the browser wasm engine](../reference/browser.md).

**Embeddable by contract.** Host rows are declared in rut source and
implemented by manifest-declared, package-local **provider artifacts** —
ideally a portable `wasi` WASI 0.3 component implementing the fixed
`rut:provider@1.0.0` WIT contract, or a browser `web-wasm` core module on
the shared core ABI v1 — loaded under host policy; an in-process `rust`
declaration is the trusted-host exception. Every crossing is
type-checked against reified shapes; providers bind to the exact package
`Spec`, and the host owns time, I/O, budgets, and policies. See [the host
boundary](host-boundary.md).

## Why not JavaScript

The case against shipping a JS engine — not just this or that
implementation — is fourfold, and each item has a structural answer:

1. **History debt compounds.** Two nullish values, coercing `==`,
   `typeof null`, implicit semicolons: each is a permanent liability the
   ecosystem re-implements forever. rut starts from a closed, small
   grammar — absence is `nil` on a nullable type, errors are values, and
   the handful of reserved words each name what to write instead
   (rut has no value operator at all: static type questions ask
   `is_same_type::<T, U>()`, and the compiler's internal
   `__builtin_typeof` never leaves the engine package (`builtin`)). Nothing legacy can
   accrete.

2. **Conformance means implementing the world.** A compliant engine
   needs `BigInt`, `Intl`, `Date`'s quirks, microtask ordering —
   thousands of person-hours before user code runs. rut's built-in
   contract is deliberately tiny: primitives, sequences, the keyed
   table, channels, string building. Everything else is library — JSON,
   logging, and the host's own domain are ordinary packages, several of
   them written *in rut* and replaceable.

3. **Small engines win for embedders.** rut's executable artifact is a
   standard core wasm module plus one runtime module: native hosts use
   a mature JIT engine (wasmtime), browser hosts use a pure-Rust
   engine (wasmi) inside a single wasm-bindgen outer module, and no
   host reimplements a language runtime in JavaScript. The static type
   system keeps the emitted code tight: calls bind statically whenever
   the site names one concrete type, and dynamic dispatch is a checked
   table hop only where the program actually erases types.

4. **Too much memory.** JS values are boxes — per-object headers, tagged
   pointers, boxed array elements, collector overhead. rut's answer is
   layout: untagged 8-byte slots, record payloads as slot arrays, flat
   primitive buffers, and reference counting with no collector pass on
   the hot path. Only immutable `string` literals and metadata live in the
   static data pool; composite literals allocate fresh cells.

## What "no dynamic typing" leaves you

Erasure is never silent — it is spelled and checked:

- **Interface-typed values** (`s: Drawable`) for polymorphism. Dispatch is
  dynamic only where a value may be one of several concrete types, and an
  interface-typed value still carries its exact struct at runtime.
- **The `opaque` box** (`opaque(v)`, `opaque::downcast::<T>(o)`) for
  storage. Erasure mints a checked box; recovery checks the runtime type
  and yields `nil` on a mismatch — never a silent wrong-type read.

JSON-shaped data, heterogeneous collections, and `any`-shaped host APIs
all route through these two doors, which is what keeps "every value has
a runtime type" true without giving up dynamism where it earns its keep.

## The execution model

```text
source ──► lexer/parser ──► typecheck ──► typed IR ──► async transform
        ──► fuel checkpoints ──► structured core wasm emit + Emitted metadata
        ──► EngineInput ──► wasmtime (native) | wasmi (browser)
```

- **One guest task per engine, single-threaded guest.** A rut program
  runs as one guest task on one engine-owned thread with one shared
  linear memory, one funcref table, and one runtime stack; futures and
  tasks are cooperative interleaving on that thread, never parallel
  execution. The language and guest-wasm contract expose no threads,
  atomics, shared memory, or parallel-loop surface. Providers run in
  their own isolated Stores/Memories; the WASI component adapter's host
  worker, Rust provider workers, browser callbacks, and embedder Rust
  may run on host threads (not rut language threads) and deliver results
  through host futures — guest cells are never shared.
- **The host owns time.** The engine has a virtual clock fed by the
  host (`set_now`; browser `Date.now` epoch); timers order by
  `(deadline, sequence)` and `sleep(0)` normalizes to `sleep(1)`. A
  native host may block-wait on wake sources or drive with a virtual
  clock; the browser drives non-blocking with `nextDeadline` and
  `resume()`.
- **Fuel is coarse host protection.** Compiler-inserted checkpoints at
  typed function entries and loop bodies, plus runtime loop
  checkpoints, decrement shared i64 globals `__fuel`/`__fuel_used`.
  Exhaustion is a terminal `OutOfFuel` trap followed by an ordered
  hard reset; `0` means uncapped.
- **Traps vs catchable faults.** Language faults (overflow, nil deref,
  bounds, explicit `panic`) travel an explicit runtime fault slot and
  are catchable by the runtime's cleanup/result paths; terminal traps
  (`OutOfFuel`, `OutOfMemory`, shadow-stack overflow, host/wasm traps)
  unwind to the host and hard-reset without running guest code (there
  is no guest death hook).
- **Provider isolation.** Every provider instance runs outside the
  guest Store: `wasi` 0.3 components in their own Store/component
  instance (driven by a host worker thread; no raw provider memory
  exported), `web-wasm` core modules in their own Store with bounded
  memory, and in-process `rust` rows directly in the embedding process.
  Host state (opaque table, result tokens, host futures, policy) lives
  in `rut-host`.

## What this buys you

If you are **writing scripts**: assignments never deep-copy; memory
tears down inline when the last reference dies, while resource cleanup
is an ordinary method call you write explicitly; a miss is `nil`, a
failure is a returned `err` string, and a crash is a loud trap with a
real stack trace. If you are **embedding**: you declare your API once in
a rut
package's source (as host rows), implement it in a package-local
provider crate, and the compiler rejects every mismatched shape before
any script runs — there is no bridge boilerplate to maintain.

The rest of this section walks each pillar in depth; the tutorial shows
the day-to-day syntax, and the reference pins down exact rules.
