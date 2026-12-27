//! The embedder's host-fn binding table — built BEFORE the `Vm` exists. An
//! embedder is a host: its bindings depend on nothing but itself (the
//! closures capture their own state; the `&mut Vm` in the body's type is a
//! call-time argument), so registration happens up front and the machine's
//! construction joins the table against the program's host rows eagerly —
//! a declared-but-unbound fn is a construction error, never a mid-run trap.
//!
//! The table is keyed by dense [`HostBindingId`]s (the compiler/driver's
//! `HostKey` mapping never enters the VM). [`HostRegistry::verify_against`]
//! is the contract check, also pre-VM: the session's declared rows vs the
//! registry, panicking on drift before any rut code runs.

use std::any::Any;
use std::collections::{BTreeMap, HashSet};

use rut_ir::program::HostBindingId;
use rut_ir::types::{Shape, TypeId};

use crate::engine::{Ctx, HostCode};
use crate::engine::{HostWakes, HostWakesHandle};
use crate::host::handler::HostHandler;
use crate::host::pkg::{BoundHostPkg, HostPkgContext};

/// A binding's signature — a fixed array, no heap: max host arity 8 is
/// the boundary's own law (tuples cap at arity 8). DERIVED from the
/// callable's Rust shape (`HostHandler::SIG`), never written.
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

/// What registration produced: the table entry plus the owner of its
/// state word. `keep` moves into the Vm at the join and pins the boxed
/// body for the machine's lifetime.
pub(crate) struct HostBinding {
    pub code: HostCode,
    pub ctx: Ctx,
    pub sigs: HostSig,
    pub keep: Option<Box<dyn Any>>,
}

/// The declared binding table: binding id → `(params, ret)` shapes.
pub type ExpectedHostFns = BTreeMap<HostBindingId, (Vec<Shape>, Shape)>;

/// The embedder's binding table, handed to `Vm::new` (third argument).
pub struct HostRegistry {
    fns: BTreeMap<HostBindingId, HostBinding>,
    /// the engine's own binding ids — pre-bound, never declared by a
    /// package source row, skipped by `verify_against` structurally
    engine: HashSet<HostBindingId>,
    /// the package names an installer already claimed
    installed: HashSet<String>,
    /// rows with no mounted declaration: live but never consulted by
    /// boot or `verify_against`
    #[allow(dead_code)] // inert is its own purpose: keep the closures alive, read nothing
    inert: Vec<HostBinding>,
    /// the machine's ONE wake cell — minted HERE (the registry is
    /// built before the Vm), carried onto the machine by the boot
    /// join.
    wakes: HostWakesHandle,
}

impl HostRegistry {
    pub fn new() -> HostRegistry {
        HostRegistry {
            fns: BTreeMap::new(),
            engine: HashSet::new(),
            installed: HashSet::new(),
            inert: Vec::new(),
            wakes: HostWakes::shared(),
        }
    }

    /// The machine's ONE wake cell (a clone of the ONE Arc — identity
    /// with what the boot join carries onto the Vm).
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
    fn binding<F, A, R, K>(f: F) -> HostBinding
    where
        F: HostHandler<A, R, K> + 'static,
    {
        let boxed = Box::new(f);
        // the heap pointee is stable for the box's life; the Box handle
        // itself moves into `keep`
        let ctx = &*boxed as *const F as Ctx;
        HostBinding {
            code: F::entry,
            ctx,
            sigs: F::SIG,
            keep: Some(boxed),
        }
    }

    /// The raw registration lane: bind one callable directly under the
    /// dense runtime binding id the driver's host plan assigned.
    pub fn register<F, A, R, K>(&mut self, id: HostBindingId, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        self.fns.insert(id, Self::binding(f));
    }

    /// The async twin of [`Self::register`]: the callable answers a
    /// Rust future — `register_async!` is the sugar.
    pub fn register_async<F, A, R, K>(&mut self, id: HostBindingId, f: F)
    where
        F: HostHandler<A, R, K> + 'static,
    {
        self.register::<F, A, R, K>(id, f);
    }

    /// Install the engine's own `builtin` rows under the binding ids the
    /// driver's host plan assigned (`resolve(leaf)` answers the dense
    /// id). The installed ids are marked engine-reserved so
    /// `verify_against` skips them structurally.
    pub fn install_engine(&mut self, mut resolve: impl FnMut(&str) -> Option<HostBindingId>) {
        let pkg = crate::host::builtin::pkg();
        for (loc, b) in pkg.rows {
            if let Some(id) = resolve(&loc.leaf) {
                self.engine.insert(id);
                self.fns.insert(id, b);
            }
        }
    }

    /// The declared ↔ host-impl contract check, PANICKING before the Vm
    /// boots on three mismatch structs: declared but unbound, bound but
    /// undeclared (engine rows excepted), and signature drift.
    pub fn verify_against(&self, expected: &ExpectedHostFns) {
        for (id, (params, ret)) in expected {
            match self.fns.get(id) {
                None => panic!(
                    "host function #{id} is declared by a mounted package but never bound — register the body before Vm::new"
                ),
                Some(b) => {
                    if b.sigs.slice() != params.as_slice() || b.sigs.ret != *ret {
                        panic!(
                            "host function #{id} signature drift: the pkg declares {}, the binding is {}",
                            host_sig_str(params, ret),
                            host_sig_str(b.sigs.slice(), &b.sigs.ret)
                        );
                    }
                }
            }
        }
        for id in self.fns.keys() {
            if self.engine.contains(id) {
                continue;
            }
            if !expected.contains_key(id) {
                panic!(
                    "host function #{id} is bound but declared by no mounted package — the surface is missing"
                );
            }
        }
    }

    /// Install one driver-bound host package. Declared ids (carried on
    /// `bound.expected`) must all be bound with matching signatures;
    /// rows the driver could not resolve are already inert and never
    /// consulted.
    pub fn install_host_pkg(&mut self, ctx: &HostPkgContext, bound: BoundHostPkg) {
        if self.installed.contains(&bound.package) {
            panic!(
                "host pkg `{}` is already installed — one installer per pkg",
                bound.package
            );
        }
        for &id in &bound.expected {
            let Some(b) = bound.rows.get(&id) else {
                panic!(
                    "host function #{id} is declared by the mounted pkg but never bound — installer `{}` must register it",
                    bound.package
                );
            };
            if let Some((params, ret)) = ctx.rows_of(id) {
                if b.sigs.slice() != params.as_slice() || b.sigs.ret != *ret {
                    panic!(
                        "host function #{id} signature drift: the pkg declares {}, the binding is {}",
                        host_sig_str(params, ret),
                        host_sig_str(b.sigs.slice(), &b.sigs.ret)
                    );
                }
            }
        }
        for (id, b) in bound.rows {
            self.fns.insert(id, b);
        }
        self.inert.extend(bound.inert);
        self.installed.insert(bound.package);
    }

    /// Take one binding's keep box out (the `Vm::new` join consumes the
    /// table; the entry stays so a second row sharing the id still
    /// resolves).
    pub(crate) fn take_binding(&mut self, id: HostBindingId) -> Option<HostBinding> {
        let b = self.fns.get_mut(&id)?;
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
