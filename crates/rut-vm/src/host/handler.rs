//! The magic host handler: the fn's Rust shape IS the `.d.rut` row —
//! params/ret derive the signature, the adapter IS the dispatch-table
//! entry. [`HostParam`] reads a slot into its Rust form; [`HostHandler`]
//! solves the body shape and supplies the [`HostSlot`] code pointer.

use rut_ir::types::{Shape, TypeId};
use rut_ir::types::{
    TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_OPAQUE, TY_STR, TY_U16,
    TY_U32, TY_U64, TY_U8,
};

use crate::engine::opt_payload;
use crate::engine::Ctx;
use crate::engine::Vm;
use crate::heap::{cell_of, CellData, OpaqueRef, Slot, Trap, TrapKind};
use crate::host::registry::HostSig;
use crate::host::ret::{bytes_view, Answer};
use crate::host::Opaque;

// ---- the magic handler: the fn's Rust shape IS
// the .d.rut row — params/ret derive the signature, the adapter IS the
// dispatch-table entry ----

/// A host-fn parameter: the Rust type knows its rut SHAPE (the shaped
/// host contract, L5 — `SHAPE` replaces the old `const TY`: the boot
/// join compares structures, never a single id) and how to read
/// itself out of a slot. `Repr<'a>` is what the registered callable's
/// parameter IS — the type itself for Copy values and handles, `&'a str`
/// for borrows — and the handler bound is HRTB over `'a`, so a borrowed
/// param cannot outlive its call: the type system blocks smuggling.
///
/// The read is the unchecked fast lane (the crossing-fastpath plan,
/// phase 1): [`HostParam::read`] does raw slot-bit reads for prims, no
/// `expect_kind`, no `narrow_i64`, no string compare. It is what the
/// host-fn entry adapters ([`handler_fallible!`]/[`handler_infallible!`],
/// the `HostSlot` code pointers — the rut→host hot lane) call, and its
/// only callers.
///
/// SAFETY: calling it with a slot that does not hold the
/// declared repr is undefined (a prim read reinterprets the bits). The
/// adapters may skip the re-verification because the shape was CHECKED
/// ONCE, upstream of every call:
///
/// - the join verified the binding's `SHAPE` against the mounted
///   `.d.rut` row before the Vm boots (`HostRegistry::verify_against` —
///   a panic, so a host fn can only be dispatched under the row its own
///   Rust shape derived);
/// - the checker typed every rut call site against that same row, so
///   each argument slot holds the declared repr — the same trust
///   `Slot::as_f64` runs on ("the compiler guarantees
///   registers hold their declared types");
/// - embedder-shaped input never reaches the slots unchecked: `Vm::call`
///   runs `value_in` (kind + range) before the slots exist.
///
/// What `read` KEEPS guards genuinely dynamic facts only (plan §0.3):
/// the nil check on ref params (the transitive `??T` coercion funnel
/// leaves "nil cannot reach here" unproven), the cell-kind match on
/// borrows (that IS the read), and the owned `String`/`Vec<u8>` copy.
pub trait HostParam {
    /// The binding's shape — the structural spelling the boot join
    /// compares against the rut row.
    const SHAPE: Shape;
    type Repr<'a>;
    /// # Safety
    ///
    /// Per impl: the returned value is valid for the whole
    /// host-call scope — the snapshot slots are copies of the call's arg
    /// registers (which own their references), the arena never moves
    /// cells, and the borrowable crossing types are
    /// immutable. Nothing else may outlive the call. See the trait doc
    /// for the checked-once contract that lets the adapters skip
    /// re-verification.
    unsafe fn read<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap>;
}

macro_rules! param_prim {
    ($t:ty, $name:literal, $ty:ident) => {
        impl HostParam for $t {
            const SHAPE: Shape = Shape::elem($ty);
            type Repr<'a> = $t;
            // FAST LANE: the slot's bits ARE the value. `expect_kind` was
            // a tautology here (boot type $ty always has kind Prim($ty) —
            // the join proved the row matches at boot) and `narrow_i64`
            // re-proved what the checker already proved at the call site;
            // `as` reinterprets the raw word, it never ranges-traps.
            #[inline] // crossing-fastpath phase 2: hot read/into_slot impls
            unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
                Ok(unsafe { slot.i } as $t)
            }
        }
    };
}

param_prim!(i8, "i8", TY_I8);
param_prim!(i16, "i16", TY_I16);
param_prim!(i32, "i32", TY_I32);
param_prim!(i64, "i64", TY_I64);
param_prim!(u8, "u8", TY_U8);
param_prim!(u16, "u16", TY_U16);
param_prim!(u32, "u32", TY_U32);

/// raw-bit read — a rut `u64` lives in the slot as its own bit pattern
/// (the [`Ret`] twin below), so no i64 narrowing applies: `2^63` and up
/// arrive with the sign bit set in `slot.i` and keep their bits.
impl HostParam for u64 {
    const SHAPE: Shape = Shape::elem(TY_U64);
    type Repr<'a> = u64;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(unsafe { slot.i } as u64)
    }
}

impl HostParam for f64 {
    const SHAPE: Shape = Shape::elem(TY_F64);
    type Repr<'a> = f64;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(slot.as_f64()) // the raw union read
    }
}

impl HostParam for f32 {
    const SHAPE: Shape = Shape::elem(TY_F32);
    type Repr<'a> = f32;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(slot.as_f64() as f32)
    }
}

impl HostParam for bool {
    const SHAPE: Shape = Shape::elem(TY_BOOL);
    type Repr<'a> = bool;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(slot.as_bool()) // the slot's 0/1 word
    }
}

impl HostParam for OpaqueRef {
    const SHAPE: Shape = Shape::elem(TY_OPAQUE);
    type Repr<'a> = OpaqueRef;
    // FAST LANE + the one genuinely dynamic fact (plan §0.3): the nil
    // check STAYS — the transitive `??T` coercion funnel leaves "nil
    // cannot reach here" unproven. `expect_kind` (the Opaque-kind
    // lookup) is gone: the join pinned TY_OPAQUE to the row at boot.
    #[inline] // hot lane
    unsafe fn read<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        let p = unsafe { slot.r };
        if p.is_null() {
            return Err(Trap::new(
                TrapKind::NilDeref,
                "boundary: nil does not bind `OpaqueRef`",
            ));
        }
        Ok(vm.heap().opaque_handle(p)) // the bump is the handle's own count
    }
}

/// the typed payload view as a parameter — the payload type token is
/// checked on the way in (`from_handle`), a wrong `T` is a trap
impl<T: 'static> HostParam for Opaque<T> {
    const SHAPE: Shape = Shape::elem(TY_OPAQUE);
    type Repr<'a> = Opaque<T>;
    // FAST LANE + nil check (as `OpaqueRef`); `from_handle`'s payload
    // type token stays — it guards the Rust-side `T`, which no .d.rut
    // row can speak for.
    #[inline] // hot lane
    unsafe fn read<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        let p = unsafe { slot.r };
        if p.is_null() {
            return Err(Trap::new(
                TrapKind::NilDeref,
                "boundary: nil does not bind `Opaque`",
            ));
        }
        Opaque::from_handle(&vm.heap().opaque_handle(p))
    }
}

/// zero-copy borrow: the octets read straight out of the block store —
/// the `'a` the closure receives is the call's scope (trait doc)
impl HostParam for &str {
    const SHAPE: Shape = Shape::elem(TY_STR);
    type Repr<'a> = &'a str;
    // FAST LANE unchanged by phase 1: this read never had `expect_kind`
    // — the declared `TY_STR` is the gate fact, and `as_str` answers for
    // a str cell (the door panics on a violated shape, never UB).
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        let s = cell_of(slot).as_str();
        // SAFETY: arg-register retention + non-moving arena + immutability
        Ok(unsafe { std::mem::transmute::<&str, &'a str>(s) })
    }
}

/// zero-copy borrow
impl HostParam for &[u8] {
    const SHAPE: Shape = Shape::elem(TY_BYTES);
    type Repr<'a> = &'a [u8];
    // FAST LANE unchanged by phase 1 — as `&str`: the `bytes_view`
    // cell-kind match IS the read.
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        let b = bytes_view(slot);
        // SAFETY: as `&str` — the bytes block outlives the call
        Ok(unsafe { std::mem::transmute::<&[u8], &'a [u8]>(b) })
    }
}

/// owned copy — the explicit "I keep this data" shape
impl HostParam for String {
    const SHAPE: Shape = Shape::elem(TY_STR);
    type Repr<'a> = String;
    // FAST LANE: the copy IS the read (plan §0.3 keeps the copy); the
    // declared `TY_STR` is the gate fact, and `as_str` answers for a
    // str cell.
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(cell_of(slot).as_str().to_string())
    }
}

/// owned copy — the explicit "I keep this data" shape
impl HostParam for Vec<u8> {
    const SHAPE: Shape = Shape::elem(TY_BYTES);
    type Repr<'a> = Vec<u8>;
    // FAST LANE: as `String` — the copy stays, the kind re-check leaves.
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(cell_of(slot).bytes_copy())
    }
}

/// A crossing `?P` parameter read NIL-FLATTENED: the null slot is
/// `None` (the flat nil), a some-slot's payload — the ONE reader,
/// `engine::opt_payload` — decodes as `P` under the element's own
/// type. The fast lane as everywhere else: the join verified the
/// `?P` shape at boot, so no kind re-check; the flat-nil question IS
/// the read.
impl<P: HostParam> HostParam for Option<P> {
    const SHAPE: Shape = Shape::opt(P::SHAPE);
    type Repr<'a> = Option<P::Repr<'a>>;
    #[inline] // hot lane
    unsafe fn read<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        if unsafe { slot.r.is_null() } {
            return Ok(None); // the flat nil: zero bits, no box
        }
        let payload = opt_payload(slot)?;
        Ok(Some(unsafe { P::read(vm, payload) }?))
    }
}

/// A tuple parameter read field by field — the fast lane, no kind
/// re-check (the join verified the `Tuple(n)` shape at boot). The one
/// genuinely dynamic fact stays, as the `OpaqueRef` param's nil check:
/// the transitive `??T` coercion funnel leaves "nil cannot reach here"
/// unproven, so a null slot is the `NilDeref` trap.
macro_rules! param_tuple {
    ($($n:ident),+) => {
        impl<$($n: HostParam),+> HostParam for ($($n,)+) {
            const SHAPE: Shape = Shape::tuple(&[$($n::SHAPE),+]);
            type Repr<'a> = ($($n::Repr<'a>,)+);
            #[allow(non_snake_case, unused_assignments)] // the field walk's counter
            unsafe fn read<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
                if unsafe { slot.r.is_null() } {
                    return Err(Trap::new(
                        TrapKind::NilDeref,
                        "boundary: nil does not bind a tuple parameter",
                    ));
                }
                let cell = cell_of(slot);
                let CellData::Record { fields } = &cell.data else {
                    unreachable!("a tuple param is a record (the join verified the shape)")
                };
                let fs = fields.borrow();
                let mut i = 0usize;
                Ok(($(
                    {
                        let s = fs.get(i).unwrap_or(Slot::null());
                        i += 1;
                        unsafe { $n::read(vm, s) }?
                    },
                )+))
            }
        }
    };
}

param_tuple!(P1);
param_tuple!(P1, P2);
param_tuple!(P1, P2, P3);
param_tuple!(P1, P2, P3, P4);
param_tuple!(P1, P2, P3, P4, P5);
param_tuple!(P1, P2, P3, P4, P5, P6);
param_tuple!(P1, P2, P3, P4, P5, P6, P7);
param_tuple!(P1, P2, P3, P4, P5, P6, P7, P8);

/// The body-return kind marker, solved by which impl the callable's
/// return type matches — never written by the embedder (only named by
/// the turbofish's `_`).
pub enum Infallible {}
pub enum Fallible {}
/// The async handler marker: the callable answers a Rust
/// `Future<Output = Result<T, Trap>>` and the adapter mints the rut
/// `Future<T>` eagerly through the engine.
pub enum Async {}

/// The magic: one blanket family (macro, arities 0..=8, both body
/// shapes) whose `entry` adapter IS the `HostSlot` code pointer. The
/// table stays uniform — `call_host` never learns what shape produced
/// the entry (plan §3.3/§3.6). The DECLARED return rides the entry
/// (L5d): the engine hands the thunk's own return row in, and the
/// adapter writes the answer under it (`R::into_slot(vm, ret)`).
///
/// Public because the exported `register_async!` macro expands to a
/// `register_async` call whose bounds mention it — an embedder never
/// names or implements it directly.
pub trait HostHandler<A, R, K>: 'static {
    /// the derived `.d.rut` row — SHAPES (the shaped host contract,
    /// L5), a fixed array, no heap
    const SIG: HostSig;
    fn entry(vm: &mut Vm, slots: &[Slot], ctx: Ctx, ret: TypeId) -> Slot;
}

macro_rules! handler_fallible {
    ($($n:ident),*) => {
        impl<F, $($n: HostParam,)* R: Answer> HostHandler<($($n,)*), R, Fallible> for F
        where
            F: for<'a> FnMut(&mut Vm, $($n::Repr<'a>,)*) -> Result<R, Trap> + 'static,
        {
            const SIG: HostSig =
                HostSig::new(&[$($n::SHAPE,)*], R::SHAPE);
            #[allow(non_snake_case, unused_variables, unused_mut)] // the `let`s carry the type-param names (A1..A8)
            fn entry(vm: &mut Vm, slots: &[Slot], ctx: Ctx, ret: TypeId) -> Slot {
                // SAFETY: ctx is Box<F>, owned by the host lane capsule
                // for the machine's lifetime; single thread
                let f = unsafe { &mut *(ctx as *mut F) };
                let mut run = || -> Result<R, Trap> {
                    // params through the unchecked fast lane (`read`):
                    // the join verified the sig, the checker
                    // typed the site — no per-call re-verification
                    let mut args = slots.iter();
                    $( let $n = unsafe { $n::read(vm, args.next().copied().expect("sig arity")) }?; )*
                    f(vm, $($n,)*)
                };
                match run() {
                    // the answer writes under the DECLARED row (L5d)
                    Ok(out) => match out.into_slot(vm, ret) {
                        Ok(s) => s,
                        Err(t) => vm.trap_taken(t),
                    },
                    Err(t) => vm.trap_taken(t),
                }
            }
        }
    };
}

macro_rules! handler_infallible {
    ($($n:ident),*) => {
        impl<F, $($n: HostParam,)* R: Answer> HostHandler<($($n,)*), R, Infallible> for F
        where
            F: for<'a> FnMut(&mut Vm, $($n::Repr<'a>,)*) -> R + 'static,
        {
            const SIG: HostSig =
                HostSig::new(&[$($n::SHAPE,)*], R::SHAPE);
            #[allow(non_snake_case, unused_variables, unused_mut)] // the `let`s carry the type-param names (A1..A8)
            fn entry(vm: &mut Vm, slots: &[Slot], ctx: Ctx, ret: TypeId) -> Slot {
                // SAFETY: as the fallible impl — Box<F> via the host lane capsule
                let f = unsafe { &mut *(ctx as *mut F) };
                let out = {
                    // params through the unchecked fast lane (`read`) —
                    // as the fallible impl above
                    let mut args = slots.iter();
                    $( let $n = match unsafe { $n::read(vm, args.next().copied().expect("sig arity")) } {
                        Ok(a) => a,
                        Err(t) => return vm.trap_taken(t),
                    }; )*
                    f(vm, $($n,)*)
                };
                // the answer writes under the DECLARED row (L5d)
                match out.into_slot(vm, ret) {
                    Ok(s) => s,
                    Err(t) => vm.trap_taken(t),
                }
            }
        }
    };
}

handler_fallible!();
handler_fallible!(A1);
handler_fallible!(A1, A2);
handler_fallible!(A1, A2, A3);
handler_fallible!(A1, A2, A3, A4);
handler_fallible!(A1, A2, A3, A4, A5);
handler_fallible!(A1, A2, A3, A4, A5, A6);
handler_fallible!(A1, A2, A3, A4, A5, A6, A7);
handler_fallible!(A1, A2, A3, A4, A5, A6, A7, A8);

handler_infallible!();
handler_infallible!(A1);
handler_infallible!(A1, A2);
handler_infallible!(A1, A2, A3);
handler_infallible!(A1, A2, A3, A4);
handler_infallible!(A1, A2, A3, A4, A5);
handler_infallible!(A1, A2, A3, A4, A5, A6);
handler_infallible!(A1, A2, A3, A4, A5, A6, A7);
handler_infallible!(A1, A2, A3, A4, A5, A6, A7, A8);

macro_rules! handler_async {
    ($($n:ident),*) => {
        impl<F, $($n: HostParam,)* Fut, T> HostHandler<($($n,)*), T, Async> for F
        where
            F: FnMut($($n::Repr<'static>,)*) -> Fut + 'static,
            Fut: std::future::Future<Output = Result<T, Trap>> + 'static,
            T: Answer + 'static,
        {
            const SIG: HostSig =
                HostSig::new(&[$($n::SHAPE,)*], Shape::future(T::SHAPE));
            #[allow(non_snake_case, unused_variables, unused_mut)]
            fn entry(vm: &mut Vm, slots: &[Slot], ctx: Ctx, ret: TypeId) -> Slot {
                // SAFETY: ctx is Box<F>, owned by the host lane capsule
                // for the machine's lifetime; single thread
                let f = unsafe { &mut *(ctx as *mut F) };
                let mut args = slots.iter();
                let fut = {
                    $(
                        let $n = match unsafe {
                            $n::read(vm, args.next().copied().expect("sig arity"))
                        } {
                            Ok(a) => a,
                            Err(t) => return vm.trap_taken(t),
                        };
                    )*
                    f($($n,)*)
                };
                match vm.alloc_host_future(ret, Box::new(crate::host::future::HostFuture::new(fut))) {
                    Ok(s) => s,
                    Err(t) => vm.trap_taken(t),
                }
            }
        }
    };
}

handler_async!();
handler_async!(A1);
handler_async!(A1, A2);
handler_async!(A1, A2, A3);
handler_async!(A1, A2, A3, A4);
handler_async!(A1, A2, A3, A4, A5);
handler_async!(A1, A2, A3, A4, A5, A6);
handler_async!(A1, A2, A3, A4, A5, A6, A7);
handler_async!(A1, A2, A3, A4, A5, A6, A7, A8);

/// The registration sugar: writes the name and the callable, nothing
/// else — the marker tuple comes from the closure's own param types.
/// The plain `register` method infers single-param closures on its own;
/// from two params on, the compiler needs the marker spelled, and this
/// macro spells it from the shape you already wrote:
///
/// ```ignore
/// rut_vm::register!(hosts, "calc::hypot", |vm: &mut Vm, a: f64, b: f64| -> Result<f64, Trap> {
///     Ok(a.hypot(b))
/// });
/// ```
/// The registration sugar for shapes the compiler cannot infer on its
/// own (two params and up): spell the marker tuple once and the closure
/// stays plain — no turbofish, no param annotations, the expected
/// signature does the typing.
///
/// ```ignore
/// rut_vm::register!(hosts, "calc::hypot", (f64, f64) -> f64, |vm, a, b| a.hypot(b));
/// rut_vm::register!(hosts, "re::boost", (i64,) -> i64, |vm, x| {
///     let y: i64 = vm.call("inner", (x,))?;
///     Ok(y + 1)
/// });
/// ```
#[macro_export]
macro_rules! register {
    ($hosts:expr, $name:literal, ($($t:ty),* $(,)?) -> $ret:ty, $closure:expr $(,)?) => {
        $hosts.register::<_, ($($t,)*), $ret, _>($name, $closure)
    };
    ($hosts:expr, $name:literal, ($($t:ty),* $(,)?), $closure:expr $(,)?) => {
        $hosts.register::<_, ($($t,)*), _, _>($name, $closure)
    };
}
