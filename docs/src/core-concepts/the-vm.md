# The bytecode VM

Everything a rut program becomes is a **typed bytecode** executed by a
register VM. There is no JIT, no interpreter tiering, no runtime
speculation: the compiler does all optimization ahead of time, and what
runs is exactly what was compiled. This chapter is the tour of that
artifact — the instruction set, the compiled `Program`, the load-time
verification, and the interpreter's execution and budgeting model.

## One VM, one thread, one heap

```rust
pub struct Vm {
    code: Code,                   // linked program + image + consts + threaded table
    heap: Heap,                   // the RC heap — refcounted, self-managed
    stack: CallStack,             // the ONE call stack: frame records + register windows
    budget: Budget,               // fuel: the per-op countdown + the ops-spent counter
    hosts: HostLane,              // the host-fn dispatch rows (joined from
                                  // the HostRegistry at construction) and the trap channel
    sched: Sched,                 // the async driving loop: ready frames, sleep
                                  // timers, the virtual clock, the wake cell
}
```

`Vm`'s state fields are private. The linked program is read through `vm.program()`, and the heap and budget are observed or refueled through the telemetry/budget doors — `vm.heap_usage()`, `vm.heap_peak()`, `vm.fuel_used()`, and `vm.add_fuel()`. Engine domain modules borrow the capsules only through capsule methods; `Domains` is engine-internal.

A VM is single-threaded by construction (`!Send`). The host holds one
and drives it with methods: `call` an offer fn, then
`run_until_idle(wait)` — the engine's driving loop to idle or trap —
or, for a frame-per-tick event loop or a test, the raw doors
(`run_ready` to drain woken frames, `next_deadline` for the timer
wheel, `drive` for a single resumption). See [the host
boundary](host-boundary.md) for the embed loop, [the async
model](async-model.md) for the queues' role in scheduling, and [the
embedder's driving
contract](../reference/embedding.md#the-embedders-driving-contract)
for the loop itself.

## Typed bytecode

The instruction set is register-based: operands are `u16` indices into
the frame's window on the VM's one stack (a register is a frame slot —
the name is the addressing mode, not a hardware register), and **every
register has a static type recorded in the function's signature**. That single decision is what lets the
hot path stay tag-free (see [reified types](reified-types.md)) and what
makes refcounting precise: the compiler emits plain moves for scalars
and retain/release moves for references, with no runtime tag checks.

Ops are small and fixed-size, with variadic operand lists (call
arguments, branch tables) living in per-function pools. A representative
sample:

```text
mov / movref   rD, rS        ; move; the ref form retains new, releases old
i32add, f64mul, ...          ; typed arithmetic — the opcode selects the
                             ; kind, the width rides the op
icmp, fcmp     rD, a, b      ; compares -> bool
call / callm   f, args       ; direct call / direct method call
calli          slot, recv    ; interface itable call (dynamic dispatch)
callnat        nat, args     ; internal natives (string concat, ...)
newcell / getf / setf        ; mint a record, read/write a field
arrget / arrset              ; indexing — bounds checked, trap on miss
tidof          rD, rO        ; read a value's runtime type id
brtable        rIdx, arms    ; enum matching, resume dispatch
```

The type system also decides what is *not* an op:

- **Nothing static.** What the type table can answer at compile time
  becomes a constant — no "get type id" instruction. An array's length
  is runtime state, so `.len()` is a fused native, not an op.
- **Nothing polymorphic and nothing named.** An interface-typed receiver has
  exactly one op (the itable call); string concatenation is a native
  call, not an opcode.
- **Concrete memory, control flow, and two readbacks.** Ops touch
  memory only through compile-time-known layouts, plus the two reads
  reification needs: "what is it" (`tidof`) and the guarded payload
  extract behind a downcast.

## The compiled program

Compilation produces one self-contained `Program` in memory: types,
constants, functions (with their typed register signatures), and the
merged exports. Its properties matter more than its layout:

- **Deterministic.** The same sources plus the same dependency versions
  and compiler version produce an identical `Program` value
  ([the compilation model](../reference/compilation-model.md)) — the
  compiler's in-process output, not a package artifact; packages travel
  as source zips.
- **Self-describing, never shipped.** Names and source spans are retained
  for traces. The program is never written to disk as a package and no
  loader accepts one from disk: there is no strip lane and no sidecar map;
  symbolication comes from compiling the source with the running toolchain.
  See the reference on [diagnostics](../reference/diagnostics.md).
- **Link-time identity.** Type ids are module-local per compile and
  rebased into the VM's global table at link, where the interface tables
  merge by name. Cross-module interface-typed calls specialize per
  concrete argument here too — the static-dispatch rule of
  [interfaces and dispatch](interfaces-and-dispatch.md) holds across module
  boundaries.

## Verification at load

Loading re-checks each function before anything executes: register
operands against the signature, operand pools and jump targets in
range, type operands present in the type table, native slots declared,
and async state tables closed. A failed verification is a load error
naming the module and function — **nothing unverified ever executes**.
This is also where crossing rules are enforced for host-facing
signatures, so a non-crossing shape is rejected before any script runs.

Module-level `const` initialization is folded at compile time: an `Int`,
`Float`, `Str`, or `Bool` literal becomes a constant-pool entry in the
program, and
any other initializer — an operator, an enum member, a record literal,
a call — is a compile error at the checker. There is no load-time
execution at all: loading a module runs nothing.

## The interpreter loop and traps

Execution is a decode-dispatch loop over frames. A frame is the
function's code, a program counter, and a base into the machine's one
stack — its registers are the window above that base — and (for async
frames) the resume state. Calls push frames; returns pop them;
direct calls are an index plus jump, and interface calls are two loads plus
an indirect jump through the itable.

Failure is a **trap**, not an exception and not a Rust panic: integer
overflow on the plain operators, a `nil` deref, an out-of-bounds index,
a `panic(..)`, or an exhausted budget. A trap
captures the raw frame chain (rendered lazily — symbolication happens
only if someone prints it), runs destructors on the way out, and
unwinds as an `Err(Trap)` to the host call. Rut code cannot catch one;
the boundary is the catch point (see
[the host boundary](host-boundary.md)).

## Budgets

Two knobs make it safe to run third-party code: a **heap budget** and
**fuel**. Both are set at construction, and fuel is the one live budget
(`Vm::add_fuel`):

```rust
Limits { fuel: Option<u64>,             // one unit per op, counts down
         heap_limit_bytes: Option<u64> } // checked at every allocation
```

Fuel is a cheap per-op tick — one unit decremented and checked on every
op — and the heap budget is charged per allocation. The heap limit has no
live setter: a heap trap is cleared by dropping references so the retry
fits, or by rebuilding the VM with a larger budget. There is no
interrupt lane: nothing preempts a running program — natives included —
between fuel ticks ([resource limits](../reference/resource-limits.md)).

- Exhaustion is **resumable**: the trap parks the frame exactly where
  it was — the frame *is* the loop state — so the host can add fuel and
  resume; a heap stop needs references dropped so the retry fits, or a
  VM rebuilt with a larger budget. A UI host yields mid-frame; a wasm
  page grants finite fuel; a test sets finite fuel plus a virtual clock
  and gets a deterministic hang proof.
- The heap check runs *before* any write, so an out-of-memory failure
  leaves the heap byte-identical (see
  [memory](memory.md)).
- Native functions run outside the fuel budget — a hanging native is a
  host bug by contract, so keep native bodies non-blocking (there is no
  interrupt lane to preempt one).

## Why no JIT is viable

A JS engine's speed is its JIT, and the JIT exists to speculate about
polymorphic property loads. rut has no polymorphic loads: field access
is by known index, calls bind statically whenever the site names one
concrete type, generics are monomorphized, and the remaining dynamic
dispatch is an honest checked vtable hop. The optimizer's currency is
**type stability** — what the checker proves is everything the
optimizer gets — and its passes (constant folding, inlining,
monomorphization, register-level cleanup) all run ahead of time. The
result is a runtime with no warmup curve, no deoptimization
asymmetries, and per-op costs you can reason about from the bytecode
alone.

The full tables and laws live in the reference: [typed
bytecode](../reference/typed-bytecode.md), [loading and the load
verifier](../reference/loading.md#the-load-verifier), [VM
core](../reference/vm-core.md), and [resource limits and
fuel](../reference/resource-limits.md).
