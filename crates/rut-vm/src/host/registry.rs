//! The embedder's host-fn binding table — built BEFORE the `Vm` exists. An
//! embedder is a host: its bindings depend on nothing but itself (the
//! closures capture their own state; the `&mut Vm` in the body's type is a
//! call-time argument), so registration happens up front and the machine's
//! construction joins the table against the program's host thunks eagerly —
//! a declared-but-unbound fn is a construction error, never a mid-run trap.
//!
//! [`HostRegistry::verify_against`] is the contract check, also pre-VM: the
//! session's declared `.d.rut` surface vs the registry, panicking on the
//! three mismatch structs before any rut code runs.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};

use rut_ir::types::{Shape, TypeId};

use crate::engine::{Ctx, HostCode};
use crate::engine::{HostWakes, HostWakesHandle};
use crate::host::handler::HostHandler;
use crate::host::pkg::{HostPkg, HostPkgContext};

/// A binding's signature — a fixed array, no heap: max host arity 8 is
/// the boundary's own law (tuples cap at arity 8). DERIVED from the
/// callable's Rust shape (`HostHandler::SIG`), never written. The sig
/// carries SHAPES (the shaped host contract, L5) — the structural
/// spelling the boot join compares against the rut row, never a type
/// id (no host signature names an anonymous type by id). Public
/// because `HostHandler` is (the exported registration macros expand
/// to bounds and consts that mention it).
#[derive(Clone, Copy)]
pub struct HostSig {
    pub params: [Shape; 8],
    pub ret: Shape,
    pub n: u8,
}

impl HostSig {
    pub const fn new(params: &[Shape], ret: Shape) -> HostSig {
        let mut a = [Shape::elem(TypeId::from_bits(0)); 8];
        let mut i = 0;
        while i < params.len() && i < 8 {
            a[i] = params[i];
            i += 1;
        }
        HostSig {
            params: a,
            ret,
            n: params.len() as u8,
        }
    }

    pub fn slice(&self) -> &[Shape] {
        &self.params[..self.n as usize]
    }
}
/// What [`HostRegistry::register`] produced: the table entry plus the
/// owner of its state word. `keep` moves into the Vm at the join and
/// pins the boxed body for the machine's lifetime (single thread,
/// the same trust the threaded loop's raw pointers run on).
pub(crate) struct HostBinding {
    pub code: HostCode,
    pub ctx: Ctx,
    pub sigs: HostSig,
    pub keep: Option<Box<dyn Any>>,
}

/// The dispatch-table row, dense by func idx after the join. Copy: the
/// hot path copies one entry out and dispatches.
/// A host pkg's expected binding table: `<scope>::<name>` →
/// `(params, ret)` shapes — the `.d.rut` declarations a mounting
/// session holds, checked against a registry by
/// [`HostRegistry::verify_against`].
pub type ExpectedHostFns = BTreeMap<String, (Vec<Shape>, Shape)>;

/// The embedder's binding table, handed to `Vm::new` (third argument).
pub struct HostRegistry {
    fns: HashMap<String, HostBinding>,
    /// the scopes an [`HostPkg`] installer already claimed — one
    /// installer per pkg; a second `install_host_pkg` for the same
    /// scope is a wiring bug and panics
    installed_scopes: std::collections::HashSet<String>,
    /// the machine's ONE wake cell — minted HERE (the registry is
    /// built before the Vm), carried onto the machine by the boot
    /// join. Every host future's waker bumps it, so a driving loop
    /// parked on it wakes exactly when host work makes progress (the
    /// run-waits-host-futures lane's substrate).
    wakes: HostWakesHandle,
}

impl HostRegistry {
    pub fn new() -> HostRegistry {
        let mut hosts = HostRegistry {
            fns: HashMap::new(),
            installed_scopes: std::collections::HashSet::new(),
            wakes: HostWakes::shared(),
        };
        // THE ENGINE'S OWN ROWS: the VM seeds the `builtin` engine surface's
        // native rows (the intrinsic table's host half). An embedder
        // never registers them; `verify_against` treats the scope as
        // pre-bound.
        let HostPkg { scope, rows } = crate::host::builtin::pkg();
        for (name, b) in rows {
            hosts.fns.insert(format!("{scope}::{name}"), b);
        }
        hosts.installed_scopes.insert(scope);
        hosts
    }

    /// The machine's ONE wake cell (a clone of the ONE Arc — identity
    /// with what the boot join carries onto the Vm). Embedders and
    /// tests read it to park a waiter or assert the identity; host
    /// futures wake through `Vm::host_waker` (the machine's copy) so a
    /// row always wires against the machine it runs on.
    pub fn wakes(&self) -> HostWakesHandle {
        self.wakes.clone()
    }
}

impl Default for HostRegistry {
    fn default() -> HostRegistry {
        HostRegistry::new()
    }
}

impl HostRegistry {
    /// The magic: the callable's Rust shape IS the `.d.rut` row —
    /// `hosts.register("mathy::abs", |_vm, x: f64| x.abs())`. The
    /// signature is DERIVED (`F::SIG`, a fixed array, no heap); the
    /// adapter `F::entry` IS the table entry. Infallible `-> R` and
    /// fallible `-> Result<R, Trap>` bodies both fit — `K` is solved by
    /// whichever impl the body's return type matches, and never written.
    /// A param type with no `Arg` impl is a compile error here. For
    /// two-plus params the compiler needs the marker spelled — use the
    /// [`register!`](crate::register) sugar and the closure stays plain.
    pub fn register<F, A, R, K>(&mut self, name: &str, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        let boxed = Box::new(f);
        // the heap pointee is stable for the box's life; the Box handle
        // itself moves into `keep`
        let ctx = &*boxed as *const F as Ctx;
        self.fns.insert(
            name.to_string(),
            HostBinding {
                code: F::entry,
                ctx,
                sigs: F::SIG,
                keep: Some(boxed),
            },
        );
    }

    /// The async twin of [`Self::register`]: the callable answers a
    /// Rust future — `register_async!` is the sugar. The derived
    /// signature's return shape is `Shape::future(answer)`, the one row
    /// a `host async function` declares.
    pub fn register_async<F, A, R, K>(&mut self, name: &str, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        self.register::<F, A, R, K>(name, f);
    }

    /// The `.d.rut` ↔ host-impl contract check, PANICKING
    /// before the Vm boots on three mismatch structs:
    ///
    /// - declared but unbound — a rut call would trap mid-run;
    /// - bound but undeclared — the pkg's surface lies about what exists;
    /// - signature drift — the crossing values would be misinterpreted.
    ///
    /// `expected` is the mounting session's table
    /// (`Session::expected_host_fns`). An embedder wiring bug is a
    /// panic, never a rut diagnostic.
    pub fn verify_against(&self, expected: &ExpectedHostFns) {
        for (name, (params, ret)) in expected {
            match self.fns.get(name) {
                None => panic!(
                    "host function `{name}` is declared by a mounted package but never bound — register the body before Vm::new"
                ),
                Some(b) => {
                    if b.sigs.slice() != params.as_slice() || b.sigs.ret != *ret {
                        panic!(
                            "host function `{name}` signature drift: the pkg declares {}, the binding is {}",
                            host_sig_str(params, ret),
                            host_sig_str(b.sigs.slice(), &b.sigs.ret)
                        );
                    }
                }
            }
        }
        for name in self.fns.keys() {
            // the engine's own rows are PRE-BOUND — an embedder never
            // registers them, so an undeclared `builtin` row is not the
            // embedder's surface lie
            if name.split("::").next() == Some(crate::host::builtin::SCOPE) {
                continue;
            }
            if !expected.contains_key(name) {
                panic!(
                    "host function `{name}` is bound but declared by no mounted package — the surface is missing"
                );
            }
        }
    }

    /// Install one built host pkg. The contract is ASYMMETRIC, by
    /// design:
    ///
    /// - scope IS mounted: this call must bind every DECLARED row
    ///   (declared-but-unbound ⇒ panic, naming the pkg) and every bound
    ///   row the decl names must match its signature (drift ⇒ panic —
    ///   this is the ONLY drift gate on the boot path; `Vm::new`'s
    ///   `take_binding` compares nothing). Rows the decl does not name
    ///   ride as inert extras.
    /// - scope NOT mounted: the whole pkg merges inert (the
    ///   blanket-install lane — the CLI installs all of them; a program
    ///   that mounts a subset carries the rest as dead bindings).
    ///
    /// Rows live under THIS pkg's scope alone; one installer per scope
    /// (a second install for the same scope panics — a wiring bug).
    pub fn install_host_pkg(&mut self, ctx: &HostPkgContext, pkg: HostPkg) {
        if self.installed_scopes.contains(&pkg.scope) {
            panic!(
                "host pkg `{}` is already installed — one installer per pkg",
                pkg.scope
            );
        }
        if let Some(declared) = ctx.rows_of(&pkg.scope) {
            for name in declared.keys() {
                if !pkg.rows.contains_key(name) {
                    panic!(
                        "host function `{}::{name}` is declared by the mounted pkg but never bound — installer `{}` must register it",
                        pkg.scope, pkg.scope
                    );
                }
            }
            for (name, b) in &pkg.rows {
                if let Some((params, ret)) = declared.get(name) {
                    if b.sigs.slice() != params.as_slice() || b.sigs.ret != *ret {
                        panic!(
                            "host function `{}::{name}` signature drift: the pkg declares {}, the binding is {}",
                            pkg.scope,
                            host_sig_str(params, ret),
                            host_sig_str(b.sigs.slice(), &b.sigs.ret)
                        );
                    }
                } // undeclared rows ride — inert extras
            }
        }
        for (name, b) in pkg.rows {
            // the full registration name is formed ONCE, at the merge
            self.fns.insert(format!("{}::{name}", pkg.scope), b);
        }
        self.installed_scopes.insert(pkg.scope);
    }

    /// Take one binding out (the `Vm::new` join consumes the table; the
    /// leftover entries are the embedder's business — `verify_against`
    /// is the check that they were all declared).
    pub(crate) fn take_binding(&mut self, name: &str) -> Option<HostBinding> {
        // take the keep box (its ctx word must stay alive — the FIRST
        // claim moves it into the Vm) but leave the entry: one binding
        // may legitimately back several FuncCodes — the decl row and
        // the compiler-minted thunk of the sleep yield are two bodies
        // of the same host fn
        let b = self.fns.get_mut(name)?;
        let keep = b.keep.take();
        Some(HostBinding {
            code: b.code,
            ctx: b.ctx,
            sigs: b.sigs,
            keep,
        })
    }
}
/// Name a boot-table type id for a panic message (ids are stable) —
/// the ELEMENT arms only: a shape's `?` and tuple structure is named
/// by [`host_shape_str`], which walks to this door per leaf.
fn host_ty_name(t: TypeId) -> String {
    use rut_ir::types::*;
    match t {
        TY_NIL => "nil",
        TY_BOOL => "bool",
        TY_STR => "str",
        TY_BYTES => "bytes",
        TY_F32 => "f32",
        TY_F64 => "f64",
        TY_I8 => "i8",
        TY_I16 => "i16",
        TY_I32 => "i32",
        TY_I64 => "i64",
        TY_U8 => "u8",
        TY_U16 => "u16",
        TY_U32 => "u32",
        TY_U64 => "u64",
        TY_OPAQUE => "opaque",
        _ => return format!("#{t:?}"),
    }
    .to_string()
}

/// Spell a [`Shape`] for a panic message — `Elem` through
/// [`host_ty_name`], `Opt` as `?` + the inner shape, a tuple as
/// `(a, b, ..)` (the shaped host contract's drift text, L5).
fn host_shape_str(s: &Shape) -> String {
    host_shape_at(s.nodes(), &mut 0)
}

/// The prefix walk under [`host_shape_str`]: a `Tuple(n)` node claims
/// the next *n* COMPLETE sub-shapes, so the reader recurses with one
/// shared cursor.
fn host_shape_at(nodes: &[rut_ir::types::Node], i: &mut usize) -> String {
    use rut_ir::types::Node;
    let Some(node) = nodes.get(*i) else {
        return "#truncated".to_string();
    };
    *i += 1;
    match node {
        Node::Elem(t) => host_ty_name(*t),
        Node::Opt => format!("?{}", host_shape_at(nodes, i)),
        Node::Future => format!("Future<{}>", host_shape_at(nodes, i)),
        Node::Tuple(n) => {
            let parts: Vec<String> = (0..*n).map(|_| host_shape_at(nodes, i)).collect();
            format!("({})", parts.join(", "))
        }
    }
}

/// Spell a `(params) -> ret` signature for a panic message.
fn host_sig_str(params: &[Shape], ret: &Shape) -> String {
    format!(
        "({}) -> {}",
        params
            .iter()
            .map(host_shape_str)
            .collect::<Vec<_>>()
            .join(", "),
        host_shape_str(ret)
    )
}
