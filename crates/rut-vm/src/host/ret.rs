//! The typed host return: a rut → Rust conversion. Rust types are the
//! currency of `Vm::call`/`Vm::resume` and of host-fn bodies; `Value`/`Slot`
//! are the internal marshaling formats, invisible outside the crate. Owned
//! impls (`String`, `Vec<u8>`) are the explicit "I keep this data" copy;
//! `&str`/`&[u8]` host params (the handler lane) borrow the block store
//! zero-copy. `Option<T>` reads a crossing `?T` NIL-FLATTENED (nil → `None`,
//! the box's payload → `Some`) and ANSWERS through the three boot lanes:
//! `Option<String>`/`Option<Vec<u8>>`/the opaque handles mint the opt box
//! under `?str`/`?bytes`/`?opaque` (a `None` is the flat nil); other `T`s
//! have no lane and trap (see `OPT_TY`). `Value` itself is also a `Ret`: the
//! positional decode for hosts that read the raw driver result
//! (`Value::Tuple` for a pair return) instead of a typed shape.

use rut_ir::types::{PrimTy, TyKind, TypeId};
use rut_ir::types::{
    HOST_BOX_TID, TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL,
    TY_OPAQUE, TY_OPT_BYTES, TY_OPT_OPAQUE, TY_OPT_STR, TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
};

use crate::engine::Vm;
use crate::heap::{cell_of, CellData, OpaqueRef, Slot, Trap, TrapKind};
use crate::host::Opaque;
use crate::host::Value;

/// A rut → Rust conversion: read a slot under its declared type.
/// `declared` is program-relative (the offer's/field's own id), so the
/// check catches an embedder passing the wrong Rust shape — a trap naming
/// both sides, never UB.
pub trait Ret: Sized {
    /// the fixed boot type this Rust type binds against (the
    /// `HOST_BOX_TID` sentinel — scope 4095, never mounted — when the
    /// id is program-relative: tuples)
    const TY: TypeId = HOST_BOX_TID;
    /// the boot `?T` answer row this type's option binds (the
    /// legal-host-returns phase): the `HOST_BOX_TID` sentinel — no
    /// lane, so `Option<Self>` cannot cross back as a host-fn answer
    const OPT_TY: TypeId = HOST_BOX_TID;
    /// a short Rust-side name for trap messages
    fn rust_name() -> &'static str;
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap>;
    /// Rust → rut: build a slot that owns its references (a host-fn
    /// return or `call` argument). The returned slot's reference count —
    /// if any — belongs to the caller.
    fn into_slot(self, vm: &mut Vm) -> Result<Slot, Trap> {
        let _ = vm;
        Err(Trap::new(
            TrapKind::Invalid,
            format!(
                "`{}` does not cross as a host-fn argument or return",
                Self::rust_name()
            ),
        ))
    }
}

/// check the declared type's kind; a mismatch is a trap naming both sides
pub(crate) fn expect_kind(vm: &Vm, slot: Slot, declared: TypeId, rust: &str) -> Result<(), Trap> {
    let bad = |m: String| {
        Trap::new(
            TrapKind::Invalid,
            format!(
                "boundary: got `{}` where `{rust}` binds: {m}",
                vm.prog.type_name(declared)
            ),
        )
    };
    if unsafe { slot.r.is_null() }
        && !matches!(vm.prog.types.kind(declared), TyKind::Prim(_) | TyKind::Nil)
    {
        // a null ref slot only ever binds a primitive (or nil)
        return Err(bad("nil does not bind a reference type".into()));
    }
    match vm.prog.types.kind(declared) {
        TyKind::Prim(PrimTy::U8) if rust == "u8" => Ok(()),
        TyKind::Prim(PrimTy::U16) if rust == "u16" => Ok(()),
        TyKind::Prim(PrimTy::U32) if rust == "u32" => Ok(()),
        TyKind::Prim(PrimTy::U64) if rust == "u64" => Ok(()),
        TyKind::Prim(PrimTy::I8) if rust == "i8" => Ok(()),
        TyKind::Prim(PrimTy::I16) if rust == "i16" => Ok(()),
        TyKind::Prim(PrimTy::I32) if rust == "i32" => Ok(()),
        TyKind::Prim(PrimTy::I64) if rust == "i64" => Ok(()),
        TyKind::Prim(PrimTy::F32) if rust == "f32" => Ok(()),
        TyKind::Prim(PrimTy::F64) if rust == "f64" => Ok(()),
        TyKind::Prim(PrimTy::Bool) if rust == "bool" => Ok(()),
        TyKind::Str if rust == "String" || rust == "&str" => Ok(()),
        TyKind::Bytes if rust == "Vec<u8>" || rust == "&[u8]" => Ok(()),
        TyKind::Opaque if rust.starts_with("Opaque") => Ok(()),
        TyKind::Nil if rust == "()" => Ok(()),
        TyKind::Struct { fields }
            if vm.prog.types.type_at(declared).name.id == rut_ir::sym::TUPLE =>
        {
            // arity is checked by the caller's field loop; here only the
            // "is it the anonymous tuple family" question
            let _ = fields;
            Ok(())
        }
        // an async frame is engine machinery — never a crossing shape
        TyKind::AsyncFrame { .. } => Err(bad("an engine frame never crosses the boundary".into())),
        _ => Err(bad("kind mismatch".into())),
    }
}

/// the `&[u8]` view over a `bytes` cell — the block store's own octets
pub(crate) fn bytes_view<'a>(slot: Slot) -> &'a [u8] {
    use crate::heap::ArrKind;
    match &cell_of(slot).data {
        CellData::Str(v) => v.bytes(),
        CellData::Array { items, .. } if items.borrow().kind == ArrKind::U8 => {
            let d = items.borrow();
            // SAFETY: the block lives as long as the cell (arg retention)
            unsafe { std::slice::from_raw_parts(d.block, d.len as usize) }
        }
        // a window: the borrowed octet run parent[off..off+len] — the
        // view retains the parent, and the window bounds were
        // validated at slice time (the same read-through the str
        // view's `as_bytes` arm runs)
        CellData::ArrView { parent, off, len } => {
            let p = cell_of(*parent);
            match &p.data {
                CellData::Array { items, .. } if items.borrow().kind == ArrKind::U8 => {
                    let d = items.borrow();
                    // SAFETY: as the owned arm — the view's arg
                    // register retains the cell, the cell retains the
                    // parent, and parent blocks never move
                    unsafe { std::slice::from_raw_parts(d.block.add(*off as usize), *len as usize) }
                }
                _ => &[],
            }
        }
        _ => &[],
    }
}

pub(crate) fn narrow_i64<T: TryFrom<i64>>(n: i64, rust: &str) -> Result<T, Trap> {
    T::try_from(n).map_err(|_| {
        Trap::new(
            TrapKind::Invalid,
            format!("boundary: `{n}` does not fit `{rust}`"),
        )
    })
}

macro_rules! int_ret {
    ($t:ty, $name:literal, $ty:ident) => {
        impl Ret for $t {
            const TY: TypeId = $ty;
            fn rust_name() -> &'static str {
                $name
            }
            fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
                expect_kind(vm, slot, declared, $name)?;
                narrow_i64::<$t>(unsafe { slot.i }, $name)
            }
            #[inline] // crossing-fastpath phase 2: hot read/into_slot impls
            fn into_slot(self, _vm: &mut Vm) -> Result<Slot, Trap> {
                Ok(Slot::int(self as i64))
            }
        }
    };
}

int_ret!(i8, "i8", TY_I8);
int_ret!(i16, "i16", TY_I16);
int_ret!(i32, "i32", TY_I32);
int_ret!(i64, "i64", TY_I64);
int_ret!(u8, "u8", TY_U8);
int_ret!(u16, "u16", TY_U16);
int_ret!(u32, "u32", TY_U32);

/// raw-bit read: a rut `u64` lives in the slot as its own bit pattern —
/// no i64 narrowing applies
impl Ret for u64 {
    const TY: TypeId = TY_U64;
    fn rust_name() -> &'static str {
        "u64"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "u64")?;
        Ok(unsafe { slot.i } as u64)
    }
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm) -> Result<Slot, Trap> {
        Ok(Slot::int(self as i64))
    }
}

impl Ret for f64 {
    const TY: TypeId = TY_F64;
    fn rust_name() -> &'static str {
        "f64"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "f64")?;
        Ok(slot.as_f64())
    }
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm) -> Result<Slot, Trap> {
        Ok(Slot::float(self))
    }
}

impl Ret for f32 {
    const TY: TypeId = TY_F32;
    fn rust_name() -> &'static str {
        "f32"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "f32")?;
        Ok(slot.as_f64() as f32)
    }
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm) -> Result<Slot, Trap> {
        Ok(Slot::float(self as f64))
    }
}

impl Ret for bool {
    const TY: TypeId = TY_BOOL;
    fn rust_name() -> &'static str {
        "bool"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "bool")?;
        Ok(slot.as_bool())
    }
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm) -> Result<Slot, Trap> {
        Ok(Slot::bool(self))
    }
}

impl Ret for () {
    const TY: TypeId = TY_NIL;
    fn rust_name() -> &'static str {
        "()"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "()")?;
        let _ = slot;
        Ok(())
    }
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm) -> Result<Slot, Trap> {
        Ok(Slot::int(0)) // nil is the zero word
    }
}

/// owned copy — the explicit "I keep this data"
impl Ret for String {
    fn rust_name() -> &'static str {
        "String"
    }
    const TY: TypeId = TY_STR;
    const OPT_TY: TypeId = TY_OPT_STR;
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "String")?;
        Ok(cell_of(slot).as_str().to_string())
    }
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm) -> Result<Slot, Trap> {
        vm.heap.alloc_str(self)
    }
}

/// owned copy — the explicit "I keep this data"
impl Ret for Vec<u8> {
    fn rust_name() -> &'static str {
        "Vec<u8>"
    }
    const TY: TypeId = TY_BYTES;
    const OPT_TY: TypeId = TY_OPT_BYTES;
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "Vec<u8>")?;
        Ok(cell_of(slot).bytes_copy())
    }
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm) -> Result<Slot, Trap> {
        vm.heap.alloc_bytes(self)
    }
}

impl Ret for OpaqueRef {
    const TY: TypeId = TY_OPAQUE;
    const OPT_TY: TypeId = TY_OPT_OPAQUE;
    fn rust_name() -> &'static str {
        "OpaqueRef"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "OpaqueRef")?;
        let p = unsafe { slot.r };
        if p.is_null() {
            return Err(Trap::new(
                TrapKind::NilDeref,
                "boundary: nil does not bind `OpaqueRef`",
            ));
        }
        Ok(vm.heap.opaque_handle(p))
    }
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm) -> Result<Slot, Trap> {
        let _ = vm;
        // TRANSFER: the handle's reference count becomes the slot's —
        // `mem::forget` skips the Drop release (crossing-ownership law)
        let p = self.ptr();
        std::mem::forget(self);
        Ok(Slot { r: p })
    }
}

impl<T: 'static> Ret for Opaque<T> {
    fn rust_name() -> &'static str {
        "Opaque"
    }
    const OPT_TY: TypeId = TY_OPT_OPAQUE;
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "Opaque")?;
        let p = unsafe { slot.r };
        if p.is_null() {
            return Err(Trap::new(
                TrapKind::NilDeref,
                "boundary: nil does not bind `Opaque`",
            ));
        }
        Opaque::from_handle(&vm.heap.opaque_handle(p))
    }
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm) -> Result<Slot, Trap> {
        self.handle().clone().into_slot(vm)
    }
}

/// A crossing `?T` read NIL-FLATTENED (err-channel phase 3):
/// the null slot is `None`, a some-slot is the MakeOpt box — its payload
/// decodes as `T` under the element's own type. This is the typed twin of
/// `slot_to_value`'s `TyKind::Opt` arm, so `(?T, err)` entry returns
/// decode positionally as `(Option<T>, String)`; the caller's convention
/// (exactly one of the two channels meaningful) lives with the caller.
///
/// The write direction is the legal-host-returns phase: a host-fn body
/// may answer `Option<T>` when `T` has an answer lane (`OPT_TY` —
/// `String`/`Vec<u8>`/the opaque handles). A Some mints the one-slot opt
/// box under the boot `?T` row — the payload's own reference transfers
/// into field 0 (`alloc_opt_value` stores the raw word), the box's rc
/// becomes the register's — and a None is the flat nil, the zero word.
/// A type without a lane traps: only `?str`/`?bytes`/
/// `?opaque` cross back.
impl<T: Ret> Ret for Option<T> {
    const TY: TypeId = T::OPT_TY;
    fn rust_name() -> &'static str {
        std::any::type_name::<Self>()
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        let TyKind::Opt { elem } = vm.prog.types.kind(declared) else {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "boundary: `{}` is not the option `{}` binds",
                    vm.prog.type_name(declared),
                    Self::rust_name()
                ),
            ));
        };
        if unsafe { slot.r.is_null() } {
            return Ok(None); // the flat nil: zero bits, no box
        }
        let cell = cell_of(slot);
        let CellData::Record { fields } = &cell.data else {
            return Err(Trap::new(TrapKind::Invalid, "boundary: not an option box"));
        };
        let inner = fields.borrow().get(0).ok_or_else(|| {
            Trap::new(TrapKind::Invalid, "boundary: option box without a payload")
        })?;
        Ok(Some(T::from_slot(vm, inner, *elem)?))
    }
    fn into_slot(self, vm: &mut Vm) -> Result<Slot, Trap> {
        let ty = Self::TY;
        if ty == HOST_BOX_TID {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "`Option<{}>` does not cross as a host-fn answer — only `?str`/`?bytes`/`?opaque` have answer lanes",
                    T::rust_name()
                ),
            ));
        }
        match self {
            None => Ok(Slot::int(0)), // the miss: the flat nil (the zero)
            Some(v) => {
                let raw = v.into_slot(vm)?;
                vm.heap.alloc_opt_value(ty, raw)
            }
        }
    }
}

/// tuples cross field-by-field — the record cell's own
/// field types drive each element's conversion
macro_rules! tuple_ret {
    ($($n:ident),+) => {
        impl<$($n: Ret),+> Ret for ($($n,)+) {
            fn rust_name() -> &'static str { std::any::type_name::<Self>() }
            fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
                use rut_ir::types::TyKind;
                let rust = <Self as Ret>::rust_name();
                let TyKind::Struct { fields } = vm.prog.types.kind(declared) else {
                    return Err(Trap::new(
                        TrapKind::Invalid,
                        format!("boundary: `{}` is not the record `{rust}` binds", vm.prog.type_name(declared)),
                    ));
                };
                let fields = fields.clone();
                let cell = cell_of(slot);
                let CellData::Record { fields: slots } = &cell.data else {
                    return Err(Trap::new(TrapKind::Invalid, "boundary: not a record cell"));
                };
                let want: usize = 0 $(+ { let _ = stringify!($n); 1 })+;
                let sb = slots.borrow();
                if sb.len() != want || fields.len() != want {
                    return Err(Trap::new(
                        TrapKind::Invalid,
                        format!("boundary: tuple arity {} vs {} fields", want, fields.len()),
                    ));
                }
                // the arity check above bound both sides — walk them in
                // lockstep instead of a counter (whose last bump would
                // be dead in every expansion)
                let mut fts = fields.iter();
                let mut slots_it = sb.as_slice().iter();
                Ok(($(
                    {
                        let fty = fts.next().expect("arity checked above").ty;
                        let s = slots_it.next().copied().unwrap_or(Slot::null());
                        $n::from_slot(vm, s, fty)?
                    },
                )+))
            }
        }
    };
}

tuple_ret!(A1);
tuple_ret!(A1, A2);
tuple_ret!(A1, A2, A3);
tuple_ret!(A1, A2, A3, A4);
tuple_ret!(A1, A2, A3, A4, A5);
tuple_ret!(A1, A2, A3, A4, A5, A6);
tuple_ret!(A1, A2, A3, A4, A5, A6, A7);
tuple_ret!(A1, A2, A3, A4, A5, A6, A7, A8);

/// The whole crossing as one Rust value — the POSITIONAL decode (the
/// survey §4.2 driver result): a pair return arrives as `Value::Tuple`,
/// its `?T` component already nil-flattened (`Value::Nil` / the payload's
/// value), so a host reading the raw shape — the run envelope's decoder,
/// generic tooling — reads the err convention off the second component
/// without naming `T` in its type. `slot_to_value` IS the read; into_slot
/// is meaningless (a `Value` has no declared type to bind against).
impl Ret for Value {
    fn rust_name() -> &'static str {
        "Value"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        Ok(crate::host::convert::slot_to_value(
            slot, declared, &vm.prog, &vm.heap,
        ))
    }
}
