//! 03-plugin — the host side of the chat-server example, as a small SDK.
//!
//! The layering (see README): rut's business logic is a plain class
//! (`Moderator`), the crossing protocol lives in ~15 lines of `entry fn`
//! shims, and this side mirrors it — [`Plugin`] is the typed embedder
//! surface; `vm.call` happens in exactly one place (`Plugin::fire`),
//! plus the `emit` host fn's nested render call.
//!
//! Both opaque directions meet here: rut's `Moderator` state comes back
//! as a rut-constructed `opaque`, the host's event bus goes
//! in as a host-constructed [`Opaque`]`<EventBus>` — `subscribe` and
//! `emit` are that box's callbacks, reached only through the
//! borrow guards.

use std::collections::HashMap;

use rut_vm::interp::{CallArg, Limits, Vm};
use rut_vm::{Opaque, OpaqueRef, Trap, TrapKind};

/// The host's server object — handed to rut as an opaque box. All host
/// state lives here; the host fns reach it only through the `with`/
/// `with_mut` guards, so no host state is captured in closures at all.
struct EventBus {
    subscriptions: HashMap<String, String>, // topic -> rut export name
    lines: Vec<String>,                     // the transcript, in order
    emits: u64,
    renders: u64, // nested vm.call count — the re-entrancy proof
}

/// The embedder's handle to a loaded plugin — the only owner of the VM
/// and the two Opaques. Business code sees typed methods, never
/// `vm.call`.
pub struct Plugin {
    vm: Vm,
    bus: Opaque<EventBus>,
    state: OpaqueRef,               // rut's `Moderator`, opaque to us
    table: HashMap<String, String>, // subscription snapshot from `init`
}

/// The plugin cache's HERMETIC SCRATCH root: `<tmp>/rut-03-plugin-cache`.
/// The plugin demo owns its cache wholesale — never the global dep
/// store under `$RUT_HOME` (that address law is the depot's), never a
/// write beside the project (the `.rut/cache` lane is retired) — a
/// throwaway in the tmp dir, the same home the packed bundle below is
/// written to. The demo PRIMES it from the committed dist artifacts
/// (the depot's `put` is the stand-in for the GET — see
/// `main.rs`/the test gate), so no lane here networks by
/// construction; the reads are the depot's, cache-only by law.
pub fn cache_root() -> std::path::PathBuf {
    std::env::temp_dir().join("rut-03-plugin-cache")
}

impl Plugin {
    /// Load the plugin module from a module directory (`rut.jsonc`) or a
    /// packed `.rutbundle` — the two forms of the same
    /// contract; the root spec comes from the manifest, not the caller.
    /// ONE shape for both: the driver's packer over the two seams (the
    /// directory's one door), the url rows served by the plugin demo's
    /// OWN depot (the hermetic scratch cache, primed from the committed
    /// artifacts — cache-only by construction; a bundle never fetches —
    /// it is closed, its closure rode inside at pack time). `init`
    /// registers the callback names; the table is frozen from then on.
    pub fn load(path: &std::path::Path, limits: &Limits) -> Result<Plugin, Trap> {
        let loaded = if path.is_dir() {
            let fs = rut_native::Disk::new();
            let key = path.to_string_lossy().into_owned();
            let mut depot_fs = rut_native::Disk::new();
            let depot = rut_driver::FileDepot::at(&mut depot_fs, &cache_root().to_string_lossy());
            let packed = rut_driver::Packer::builder(&fs, &depot)
                .mode(rut_driver::PackMode::Bin)
                .build()
                .pack(&key)
                .map_err(|e| Trap::new(TrapKind::Invalid, e.to_string()))?;
            rut_driver::Bundle::parse(packed.bytes())
                .and_then(|b| b.walk())
                .map_err(|e| Trap::new(TrapKind::Invalid, e.to_string()))?
        } else if path.extension().is_some_and(|e| e == "rutbundle") {
            // bundles are closed — the depot never enters the picture
            let bytes = std::fs::read(path).map_err(|e| {
                Trap::new(
                    TrapKind::Invalid,
                    format!("cannot read {}: {e}", path.display()),
                )
            })?;
            rut_driver::Bundle::parse(&bytes)
                .and_then(|b| b.walk())
                .map_err(|e| Trap::new(TrapKind::Invalid, e.to_string()))?
        } else {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "{} is neither a module directory (no `rut.jsonc`) nor a `.rutbundle`",
                    path.display()
                ),
            ));
        };
        // the embedder offers what the plugin uses: the walk's closure —
        // `server` and `pouch` resolved from the plugin manifest's
        // `[deps]` (the server surface is server/server.d.rut, no
        // hand-written Rust surface). The core prelude auto-rides.
        // Offering `calc` would DECLARE its host fns, and the
        // install-time contract (below) would rightly demand their
        // bodies.
        let compiled = loaded
            .pkgs
            .iter()
            .fold(rut_driver::RutRun::new(), |r, p| r.mount(p.clone()))
            .pkg(install())
            .entrypoint(&loaded.root)
            .compile()
            .map_err(|e| Trap::new(TrapKind::Invalid, e.to_string()))?;
        if !compiled.graph.diags.is_empty() {
            return Err(Trap::new(
                TrapKind::Invalid,
                compiled
                    .graph
                    .diags
                    .iter()
                    .map(|d| d.msg.clone())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ));
        }
        rut_vm::verify::verify(compiled.graph.program.as_ref().expect("checked above"))
            .map_err(|m| Trap::new(TrapKind::Invalid, m))?;
        // the .d.rut surface and the bound bodies agreed at the install
        // (a mismatch panics THERE, never mid-run)
        let mut vm = Vm::builder()
            .compiled(compiled)
            .limits(limits.clone())
            .build()
            .map_err(|e| Trap::new(TrapKind::Invalid, e.msg))?;

        // the handshake: bus in, state out
        let bus = Opaque::alloc(
            &mut vm,
            EventBus {
                subscriptions: HashMap::new(),
                lines: Vec::new(),
                emits: 0,
                renders: 0,
            },
        )?;
        let state: OpaqueRef = vm.call("init", (bus.handle().clone(),))?;
        let table = bus.with(|b| b.subscriptions.clone())?;
        Ok(Plugin {
            vm,
            bus,
            state,
            table,
        })
    }

    /// Dispatch one event to its subscribed rut handler. Unknown topics
    /// are dropped, not trapped — a server keeps running when a plugin
    /// didn't subscribe. (The old dynamic `fire(&[Value])` became these
    /// per-arity typed dispatchers — the plan's one dynamic call site.)
    fn dispatch(&mut self, topic: &str) -> Result<(), Trap> {
        match self.table.get(topic).cloned() {
            Some(handler) => self.vm.call::<_, ()>(&handler, (self.state.clone(),)),
            None => {
                println!("[server] no handler for `{topic}` — dropped");
                Ok(())
            }
        }
    }
    fn dispatch1<A: CallArg>(&mut self, topic: &str, arg: A) -> Result<(), Trap> {
        match self.table.get(topic).cloned() {
            Some(handler) => self.vm.call::<_, ()>(&handler, (self.state.clone(), arg)),
            None => {
                println!("[server] no handler for `{topic}` — dropped");
                Ok(())
            }
        }
    }
    fn dispatch2<A1: CallArg, A2: CallArg>(
        &mut self,
        topic: &str,
        a1: A1,
        a2: A2,
    ) -> Result<(), Trap> {
        match self.table.get(topic).cloned() {
            Some(handler) => self
                .vm
                .call::<_, ()>(&handler, (self.state.clone(), a1, a2)),
            None => {
                println!("[server] no handler for `{topic}` — dropped");
                Ok(())
            }
        }
    }

    // ---- the typed surface: what a driver or test actually uses ----

    pub fn join(&mut self, name: &str) -> Result<(), Trap> {
        self.dispatch1("join", name)
    }

    pub fn leave(&mut self, name: &str) -> Result<(), Trap> {
        self.dispatch1("leave", name)
    }

    pub fn msg(&mut self, user: &str, text: &str) -> Result<(), Trap> {
        self.dispatch2("msg", user, text)
    }

    pub fn tick(&mut self, n: i64) -> Result<(), Trap> {
        self.dispatch1("tick", n)
    }

    /// no handler: logged, no trap — the server survives a plugin that
    /// didn't subscribe (kept as its own entry point for the demo)
    pub fn unknown(&mut self) -> Result<(), Trap> {
        self.dispatch("bogus")
    }

    /// Final stats emit; returns the plugin's total message count.
    pub fn shutdown(&mut self) -> Result<i64, Trap> {
        self.vm.call("shutdown", (self.state.clone(),))
    }

    /// Everything the plugin emitted, in order.
    pub fn transcript(&self) -> Vec<String> {
        self.bus
            .with(|b| b.lines.clone())
            .expect("bus free after calls return")
    }

    /// `(emits, nested renders)` — equal counts prove every line crossed
    /// the re-entrant call.
    pub fn stats(&self) -> (u64, u64) {
        self.bus
            .with(|b| (b.emits, b.renders))
            .expect("bus free after calls return")
    }
}

/// Build the `server` pkg — the canonical small HostPkg: one builder,
/// the scope spelled once, rows under bare names (`pkg_fn!` sugar),
/// the scope prefixes at the install. Stateless: both fns unwrap the
/// bus from their receiver argument — the bus IS the state. Typed per
/// server/server.d.rut; `Plugin::load` verifies the contract.
fn install() -> rut_vm::HostPkg {
    let mut pkg = rut_vm::HostPkg::new("server");
    rut_vm::pkg_fn!(
        pkg,
        "subscribe",
        (Opaque<EventBus>, &str, &str) -> (),
        |vm: &mut Vm, bus: Opaque<EventBus>, topic: &str, handler: &str| -> Result<(), Trap> {
            bus.with_mut(vm, |_vm, b| b.subscriptions.insert(topic.to_string(), handler.to_string()))?;
            Ok(())
        },
    );

    rut_vm::pkg_fn!(
        pkg,
        "emit",
        (Opaque<EventBus>, &str, &str) -> (),
        |vm: &mut Vm, bus: Opaque<EventBus>, topic: &str, handler: &str| -> Result<(), Trap> {
            // The bus stays MUTABLY BORROWED across the nested vm.call
            // (re-entrancy + the borrow guard): `render_line` runs
            // on a fresh frame stack while the emitting handler is parked
            // mid-op, and a second `emit` fired from inside `render_line`
            // would trap on the guard instead of racing.
            bus.with_mut(vm, |vm, b| -> Result<(), Trap> {
                let line: String =
                    vm.call("render_line", (topic.to_string(), handler.to_string()))?;
                b.lines.push(line);
                b.emits += 1;
                b.renders += 1;
                Ok(())
            })?
        },
    );
    pkg.build()
}
