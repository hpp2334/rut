# Loading and the embed loop

Loading mounts a finished program and joins its host rows — it
**executes nothing**.
The host owns time, I/O, and lifetime: the VM never reads the filesystem
or a clock on its own, and the host decides when (and whether) any rut
code runs.

## From path to machine

```sh
rut run app/            # a directory with rut.jsonc
rut run app/app.zip     # its packed source zip
```

Turning a path into a booted `Vm` is the walk (`rut-native`) feeding
the run chain (`rut-driver`) feeding the builder door (`rut-vm`) —
four steps:

| step | what happens |
|---|---|
| 1. the walk | A **directory is one package**: its `rut.jsonc` names the package (`name`), its body is the file tree under `src/` reached from the barrel `src/index.rut`, and its `deps`/`dev-deps` ride the manifest ([Project structure and rut.jsonc](project-structure.md)). There is one package kind: a package that declares `export host function` rows compiles them as part of its own compile — each row's compiler identity is the structured `HostKey { spec, module, name }` (its display label is `pkg:legacy_ping` for a root row, `pkg:net:connect` for a row in `net/index.rut`), and an embedder locator is the structured `(package, module_path, leaf)` triple with the exact module path (`index.rut`, `net/index.rut`), never a concatenated `::` string. The walk packs the whole closure: `rut_driver::Packer::builder(&fs, &depot).build().pack(dir)` stages `[deps]` recursively — cycle guard, first-mount-wins, name-mismatch is an error — gating every url dep against the root's `rut.lock` (an unpinned url refuses, naming `rut install`) and verifying the fetched bytes against the lock's pin at the depot door, staging the root's `[dev-deps]` with it ([Dependency kinds](dependency-kinds.md)). A url dep is a SOURCE zip — unzipped (CRC verified in-read, DEFLATE accepted, zip64 refused), mounted as the store's extracted tree (`<deps>/<name>@<sha16>/unpack/` — the address `rut install` published; a missing or gutted tree refuses loudly — the install-first gate names `rut install`, never a temp tree beside the project) as an ordinary directory package — its rewritten dep rows resolve inside the tree. The pack never follows a packed artifact's own url rows. The yield is `Packed` (the bytes); `rut_driver::Bundle::parse(&bytes)` answers the program value — or the one-call helper `rut_native::dir_pkgs(dir)`. |
| 2. the program value | The world mounts as ONE value: `Session::builder().bundle(program)` (first mount wins per pkg name; the bundle's root package names the entrypoint). Host bodies ride the ONE non-bundle door — `.host(host_pkg)` binds a locator-keyed `HostPkg` to its unique loaded package name (ambiguous → panic), `.host_for(HostOffer::new(spec, host_pkg))` binds an explicit package key, and `.package(pkg)` folds a package crate's zip and its bodies together against the zip-root `Spec` — functions are not program data. `builtin` is mounted into every compile (the engine package, reserved against user packages); the closure check refuses a `use` name nothing offered resolves — and a head that IS mounted but undeclared by its consumer (nameability is declaration-scoped: `deps` ∪ root `dev-deps` ∪ `builtin`; [Dependency kinds](dependency-kinds.md)). |
| 3. compile the graph | `.compile()` adds the staged packages to a `Compiler` builder and calls `Compiler::compile(root)` once — parsing once into a local package table + name table, gating, compiling each module (sources, in dependency post-order) and linking into the one program, and answering the `Compilation` whose `LoadedPackages` renders diagnostics and exposes the pure `HostBindings` (`HostKey → HostBindingId`) mapping. There is no splice lane and nothing appends after the compile. Every use path resolves through the run's one resolver door, so a mounted-but-undeclared head is the dedicated D5 diagnostic naming the mount edge and the fix; a package's own compile lowers each host row as `BodyCode::Host(HostBodyCode { host_key, params, ret })`, and the Linker emits `Func::Host(HostFuncCode { binding, label, params, ret })` — `binding` is the dense `HostBindingId`, `label` is display-only; there is no `FuncCode.host` field or registration string. The driver builds a `HostPlan` over the compiled packages, installs the engine's builtin rows under their planned binding ids, and binds every offered `HostPkg`'s structured locators against the mounted package's `Spec`/`ModuleTree`. Cyclic use is a compile-graph error, never a runtime event. The Linker lays the program — the machine's tables are computed once (`Program::finish`) ([The compiler pipeline](compiler.md)). |
| 4. boot | `Vm::new_from_compiled(compiled)?.build()` joins every `Func::Host`'s `binding` id against the `Compiled`'s `HostRegistry` — a declared-but-unbound host function is a boot error. VM registry/context are keyed only by `HostBindingId` + shapes; `Spec`, `ModuleId` and `HostKey` never enter the VM. |

## The finished program

The `Program` is the executable artifact. The Linker's `Program::finish`
ends the compile by filling the
machine's tables once:
the baked representation of every type, each function's
reference-typed registers, each record's reference-typed fields, and
each function's dispatch tags. The compiler is trusted — nothing
re-checks the program, so a hand-built program (a test fixture) calls
`finish()` before `Vm::builder().program(rc)`.

## What the host can call

Callable names are exactly the program's **`offer function`s**. Their
signatures were checked against the host-crossing rule at
compile time — primitives, `str`, `bytes`, `opaque`, `?T` over a crossing
type, and crossing tuples — so a bad surface can never surprise the
embedder at call time. An `offer function -> (?T, err)` decodes positionally at
`vm.call` as a `(value, err)` pair (below).

Use paths never execute anything: importing a package mounts its
surface; only the host's calls run code.

## The embedder surface

Everything the host needs is the chain plus a handful of `Vm` methods
(the registries build before the `Vm` boots):

| call | purpose |
|---|---|
| `rut_driver::Packer::builder(&fs, &depot)..build()..pack(dir)` / `rut_native::dir_pkgs(dir)` | the walk: a directory's whole closure packed over the two seams, the program value parsed back |
| `rut_driver::Bundle::parse(&bytes)` | decode a packed source zip into a reusable program handle |
| `HostRegistry::register(id, f)` | bind a host-function body on the raw lane under its dense `HostBindingId` (from `program.host_plan().binding_id(package, module_path, leaf)`); signatures derived from the Rust shape |
| `pkg_fn!` / `pkg_async_fn!` | the `HostPkg` builder's sugar — one structured `(module_path, leaf)` locator → one row; the async twin registers one row answering `Future<T>`; explicit-id twins `pkg_fn_at!`/`pkg_async_fn_at!` take a `HostBindingId` ([embedding and native modules](embedding.md)) |
| `Bundle::host_plan()` / `Compiled::host_plan()` | the `HostPlan` — `HostKey → HostBindingId`, demand rows (`HostDemand`), context, and locator lookup (`binding_id`, `binding_id_in`, `binding_id_for_key`); `host_bindings()` exposes the compiler mapping |
| `rut_driver::Session::builder().bundle(program).host(hp).build().compile()` | the run chain: `.bundle(program)` mounts the whole world as one value (first mount wins per pkg name; the bundle's root names the entrypoint), `.host(hp)` is the binding lane for a locator-keyed `HostPkg` (unique package name; ambiguous → panic), `.host_for(HostOffer::new(spec, hp))` binds an explicit package key, `.package(pkg)` folds a package's source + bodies together — one terminal step compiles (`Result<Compiled, RunError>`) |
| `Vm::new_from_compiled(c)?.limits(l).hosts(r).build()` | boot; joins every `Func::Host` row's `HostBindingId` to its binding (a declared-but-unbound function is a construction error) |
| `vm.call(export, args) -> Result<Value, Trap>` | sync entry — typed arg/ret adapters over the boundary |
| `vm.resume()` | continue a parked frame after `add_fuel` |
| `vm.run_until_idle(wait)` | the driving protocol — the engine-owned loop: idle or trap are the only exits ([the embedder's driving contract](embedding.md#the-embedders-driving-contract)) |
| `vm.run_ready()`, `vm.next_deadline()`, `vm.pending_tasks()` | the raw driving doors — event-loop hosts and tests hand-drive with these |
| `vm.set_now(ms)` | the virtual clock |
| `vm.add_fuel(n)`, `vm.fuel_used()`, `vm.heap_usage()` | budgets and telemetry ([Resource limits and fuel](resource-limits.md)) |

Errors are values (`Result`), bugs are traps, and the host is always in
charge of time, I/O, and lifetime.

## The frame loop

An embedder that owns an event loop (a GUI, a game frame, a web page)
runs one engine frame per tick:

```rust
fn on_vsync(&mut self) {
    self.process_host_events();                 // input, network, ...
    self.rut.run_ready()?;                      // one pass: drain ready + poll parked hosts
    if let Some(d) = self.rut.next_deadline() { // earliest armed sleep
        self.schedule_wake(d);                  // host parks until then,
    }                                           // then advances the clock
    self.render_frame();
}
```

`pending_tasks()` is the idle test — zero means the program has nothing
runnable. A host that does NOT own an event loop does not hand-drive:
the engine's `run_until_idle(wait)` is the whole loop, idle or trap
([the embedder's driving contract](embedding.md#the-embedders-driving-contract)).
There is no job executor inside the VM: parking, waking, and timing
are these raw doors plus `set_now`
([Async and await](async.md)). The async surface (`Future<T>`,
`launch_future`, `sleep`, …) is `builtin`'s own, auto-mounted into every
compile ([The async model](../core-concepts/async-model.md)).

## The soft-fail law (the err channel)

An `offer function -> (?T, err)` never produces `Err`. The pair decodes at
`vm.call` as `Ok` — **with data in the pair**: a non-empty `err` string
means the turn failed softly; an empty `err` means success (nil value =
"not found"). `Err` remains exclusively the trapped turn: a bug, wiring
drift, exhausted fuel — the loud channel.

The law for host event loops (**the pump pattern**): per queued event,
call the turn's offer function, then —

- **`Ok`**: decode the pair. A non-empty err is *reported* (surfaced to
  the user/log, retained) and the loop **keeps draining**: the container
  survives, the queue proceeds, the page stays alive. A returned err must
  never poison the container or kill the drain — it is data the host acts
  on.
- **`Err`**: the pump aborts **loud** — a trapped turn is a bug, not
  data. The `Vm` itself survives for the next good turn.

On a raw JSON boundary (the wasm host), the envelope carries `"err"`
beside `"trap"`: a soft-fail run reads `{"trap": null, "err": "…"}`, a
success reads `"err": null`, and a panic sets `trap` with `"err": null`.
`trap` never fills `err`. Fuel and heap reporting are unchanged by this.

## Parse-time robustness

The same embeddability pillar holds at the other end of the pipeline: the
[frontend](frontend.md) is stack-bounded with explicit nesting budgets —
malformed or hostile module source yields diagnostics, never a host stack
overflow, and a module with diagnostics never reaches the VM.
