//! The magic host handler: the fn's Rust shape IS the `.d.rut` row —
//! params/ret derive the signature, the adapter IS the dispatch-table
//! entry. [`HostParam`] reads a slot into its Rust form; [`HostHandler`]
//! solves the body shape and supplies the [`HostSlot`] code pointer.

use rut_ir::types::TypeId;
use rut_ir::types::{
    TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_OPAQUE, TY_STR, TY_U16,
    TY_U32, TY_U64, TY_U8,
};

use crate::engine::Ctx;
use crate::engine::Vm;
use crate::heap::{cell_of, OpaqueRef, Slot, Trap, TrapKind};
use crate::host::registry::HostSig;
use crate::host::ret::{bytes_view, expect_kind, narrow_i64, Ret};
use crate::host::Opaque;

// ---- the magic handler: the fn's Rust shape IS
// the .d.rut row — params/ret derive the signature, the adapter IS the
// dispatch-table entry ----

/// A host-fn parameter: the Rust type knows its rut type and how to read
/// itself out of a slot. `Repr<'a>` is what the registered callable's
/// parameter IS — the type itself for Copy values and handles, `&'a str`
/// for borrows — and the handler bound is HRTB over `'a`, so a borrowed
/// param cannot outlive its call: the type system blocks smuggling.
///
/// The read is SPLIT (the crossing-fastpath plan, phase 1):
///
/// - [`HostParam::read`] is the **unchecked fast lane** — raw slot-bit
///   reads for prims, no `expect_kind`, no `narrow_i64`, no string
///   compare. It is what the host-fn entry adapters
///   ([`handler_fallible!`]/[`handler_infallible!`], the `HostSlot` code
///   pointers — the rut→host hot lane) call, and its only callers.
/// - [`HostParam::read_checked`] is the historical **checked read** —
///   `expect_kind` (the declared type's kind lookup + string-compare
///   match) plus the `narrow_i64` range check, then the same read. It is
///   off the hot path; it stays for embedder-path / debug verification
///   where the caller cannot claim the guarantees below.
///
/// SAFETY (`read`): calling it with a slot that does not hold the
/// declared repr is undefined (a prim read reinterprets the bits). The
/// adapters may skip the re-verification because the shape was CHECKED
/// ONCE, upstream of every call:
///
/// - the join verified the binding's `TY` against the mounted `.d.rut`
///   row before the Vm boots (`HostRegistry::verify_against` —
///   a panic, so a host fn can only be dispatched under the row its own
///   Rust shape derived);
/// - the checker typed every rut call site against that same row, so
///   each argument slot holds the declared repr — the same trust
///   `Slot::as_f64` runs on ("the verifier guarantees
///   registers hold their declared types");
/// - embedder-shaped input never reaches the slots unchecked: `Vm::call`
///   runs `value_in` (kind + range) before the slots exist.
///
/// What `read` KEEPS guards genuinely dynamic facts only (plan §0.3):
/// the nil check on ref params (the transitive `??T` coercion funnel
/// leaves "nil cannot reach here" unproven), the cell-kind match on
/// borrows (that IS the read), and the owned `String`/`Vec<u8>` copy.
pub trait HostParam {
    const TY: TypeId;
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
    /// The checked twin: the pre-phase-1 read, semantics and trap
    /// messages preserved (`expect_kind` + `narrow_i64` + read). Not on
    /// the rut→host hot path — the adapters read through [`HostParam::read`].
    /// Deliberately kept OFF the hot path (`tests/fast_lane.rs` exercises
    /// it as the debug verifier); embedder marshalling is `Ret::from_slot`.
    ///
    /// # Safety
    ///
    /// The slot must hold the declared repr for the whole host-call scope,
    /// as for [`HostParam::read`].
    #[allow(dead_code)] // the debug/embedder-verification twin — see doc
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap>;
}

macro_rules! param_prim {
    ($t:ty, $name:literal, $ty:ident) => {
        impl HostParam for $t {
            const TY: TypeId = $ty;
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
            unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
                expect_kind(vm, slot, $ty, $name)?;
                narrow_i64::<$t>(unsafe { slot.i }, $name)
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
    const TY: TypeId = TY_U64;
    type Repr<'a> = u64;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(unsafe { slot.i } as u64)
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_U64, "u64")?;
        Ok(unsafe { slot.i } as u64)
    }
}

impl HostParam for f64 {
    const TY: TypeId = TY_F64;
    type Repr<'a> = f64;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(slot.as_f64()) // the raw union read
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_F64, "f64")?;
        Ok(slot.as_f64())
    }
}

impl HostParam for f32 {
    const TY: TypeId = TY_F32;
    type Repr<'a> = f32;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(slot.as_f64() as f32)
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_F32, "f32")?;
        Ok(slot.as_f64() as f32)
    }
}

impl HostParam for bool {
    const TY: TypeId = TY_BOOL;
    type Repr<'a> = bool;
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(slot.as_bool()) // the slot's 0/1 word
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_BOOL, "bool")?;
        Ok(slot.as_bool())
    }
}

impl HostParam for OpaqueRef {
    const TY: TypeId = TY_OPAQUE;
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
        Ok(vm.heap.opaque_handle(p)) // the bump is the handle's own count
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_OPAQUE, "OpaqueRef")?;
        Self::read(vm, slot)
    }
}

/// the typed payload view as a parameter — the payload type token is
/// checked on the way in (`from_handle`), a wrong `T` is a trap
impl<T: 'static> HostParam for Opaque<T> {
    const TY: TypeId = TY_OPAQUE;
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
        Opaque::from_handle(&vm.heap.opaque_handle(p))
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_OPAQUE, "Opaque")?;
        Self::read(vm, slot)
    }
}

/// zero-copy borrow: the octets read straight out of the block store —
/// the `'a` the closure receives is the call's scope (trait doc)
impl HostParam for &str {
    const TY: TypeId = TY_STR;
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
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Self::read(vm, slot) // the historical read: the cell-kind match, nothing more
    }
}

/// zero-copy borrow
impl HostParam for &[u8] {
    const TY: TypeId = TY_BYTES;
    type Repr<'a> = &'a [u8];
    // FAST LANE unchanged by phase 1 — as `&str`: the `bytes_view`
    // cell-kind match IS the read.
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        let b = bytes_view(slot);
        // SAFETY: as `&str` — the bytes block outlives the call
        Ok(unsafe { std::mem::transmute::<&[u8], &'a [u8]>(b) })
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Self::read(vm, slot)
    }
}

/// owned copy — the explicit "I keep this data" shape
impl HostParam for String {
    const TY: TypeId = TY_STR;
    type Repr<'a> = String;
    // FAST LANE: the copy IS the read (plan §0.3 keeps the copy); the
    // declared `TY_STR` is the gate fact, and `as_str` answers for a
    // str cell — the read_checked lane's string-compare stays for the
    // checked callers.
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(cell_of(slot).as_str().to_string())
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_STR, "String")?;
        Self::read(vm, slot)
    }
}

/// owned copy — the explicit "I keep this data" shape
impl HostParam for Vec<u8> {
    const TY: TypeId = TY_BYTES;
    type Repr<'a> = Vec<u8>;
    // FAST LANE: as `String` — the copy stays, the kind re-check leaves.
    #[inline] // hot lane
    unsafe fn read<'a>(_vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        Ok(cell_of(slot).bytes_copy())
    }
    unsafe fn read_checked<'a>(vm: &Vm, slot: Slot) -> Result<Self::Repr<'a>, Trap> {
        expect_kind(vm, slot, TY_BYTES, "Vec<u8>")?;
        Self::read(vm, slot)
    }
}

/// The body-return kind marker, solved by which impl the callable's
/// return type matches — never written by the embedder (only named by
/// the turbofish's `_`).
pub enum Infallible {}
pub enum Fallible {}

/// The magic: one blanket family (macro, arities 0..=8, both body
/// shapes) whose `entry` adapter IS the `HostSlot` code pointer. The
/// table stays uniform — `call_host` never learns what shape produced
/// the entry (plan §3.3/§3.6).
///
/// Public because the exported `register_async!`/`pkg_async_fn!`
/// macros expand to `register` calls whose bounds mention it — an
/// embedder never names or implements it directly.
pub trait HostHandler<A, R, K>: 'static {
    /// the derived `.d.rut` row — a fixed array, no heap
    const SIG: HostSig;
    fn entry(vm: &mut Vm, slots: &[Slot], ctx: Ctx) -> Slot;
}

macro_rules! handler_fallible {
    ($($n:ident),*) => {
        impl<F, $($n: HostParam,)* R: Ret> HostHandler<($($n,)*), R, Fallible> for F
        where
            F: for<'a> FnMut(&mut Vm, $($n::Repr<'a>,)*) -> Result<R, Trap> + 'static,
        {
            const SIG: HostSig =
                HostSig::new(&[$($n::TY,)*], R::TY);
            #[allow(non_snake_case, unused_variables, unused_mut)] // the `let`s carry the type-param names (A1..A8)
            fn entry(vm: &mut Vm, slots: &[Slot], ctx: Ctx) -> Slot {
                // SAFETY: ctx is Box<F>, owned by vm.hosts for the
                // machine's lifetime; single thread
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
                    Ok(out) => match out.into_slot(vm) {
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
        impl<F, $($n: HostParam,)* R: Ret> HostHandler<($($n,)*), R, Infallible> for F
        where
            F: for<'a> FnMut(&mut Vm, $($n::Repr<'a>,)*) -> R + 'static,
        {
            const SIG: HostSig =
                HostSig::new(&[$($n::TY,)*], R::TY);
            #[allow(non_snake_case, unused_variables, unused_mut)] // the `let`s carry the type-param names (A1..A8)
            fn entry(vm: &mut Vm, slots: &[Slot], ctx: Ctx) -> Slot {
                // SAFETY: as the fallible impl — Box<F> via vm.hosts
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
                match out.into_slot(vm) {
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
