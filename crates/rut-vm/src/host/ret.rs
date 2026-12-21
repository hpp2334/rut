//! The typed host boundary — the two crossing halves. [`Ret`] is the
//! decode half: a rut → Rust conversion that reads a slot under its
//! declared type (`Vm::call`/`Vm::resume` and host-fn bodies' params).
//! [`Answer`] is the encode half: a Rust → rut host answer — a
//! host-fn body's return (`register!`), a `Completer`'s answer — that
//! writes its slot UNDER THE DECLARED ROW (`into_slot(vm, declared)`,
//! L5d), exactly as the read side decodes under it. A type that can
//! only be written never claims to be readable: the traits stand
//! alone, and `Value` (the positional decode for generic tooling) is
//! `Ret`-only.
//!
//! Rust types are the currency of the crossing; `Value`/`Slot` are the
//! internal marshaling formats, invisible outside the crate. Owned
//! impls (`String`, `Vec<u8>`) are the explicit "I keep this data"
//! copy; `&str`/`&[u8]` host params (the handler lane) borrow the
//! block store zero-copy.
//!
//! `Option<T>` reads a crossing `?T` NIL-FLATTENED (nil → `None`, the
//! box's payload → `Some`) and ANSWERS as `Shape::opt(T::SHAPE)` — a
//! Some mints the opt box under the DECLARED `?T` row, a None is the
//! flat nil. `(A, B, ..)` reads and answers field by field under the
//! record's own field types. Both shapes are what the boot join
//! compares — no host signature names an anonymous type by id (L5).
//!
//! Both traits are SEALED (`sealed::Sealed`, a `pub(crate)`
//! supertrait): an embedder's own value crosses as [`OpaqueRef`]
//! (minted inline) or as `Hosted<T>` (minted at the take), never as a
//! hand-rolled `Ret`/`Answer` impl — what crosses is rut-vm's own
//! vocabulary.

use rut_ir::types::{PrimTy, Shape, TyKind, TypeId};
use rut_ir::types::{
    TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL, TY_OPAQUE, TY_STR,
    TY_U16, TY_U32, TY_U64, TY_U8,
};

use crate::engine::opt_payload;
use crate::engine::Vm;
use crate::heap::{cell_of, CellData, OpaqueRef, Slot, Trap, TrapKind};
use crate::host::Opaque;
use crate::host::Value;

/// The sealing supertrait — `pub(crate)`: no crate outside rut-vm can
/// name it, so [`Ret`] and [`Answer`] are implemented inside rut-vm
/// only. What an embedder's own value crosses as is rut-vm's
/// vocabulary (`OpaqueRef`, `Hosted<T>`), never a hand-rolled impl.
pub(crate) mod sealed {
    pub trait Sealed {}
}

/// A rut → Rust conversion: read a slot under its declared type.
/// `declared` is program-relative (the offer's/field's own id), so the
/// check catches an embedder passing the wrong Rust shape — a trap naming
/// both sides, never UB.
pub trait Ret: sealed::Sealed + Sized {
    /// a short Rust-side name for trap messages
    fn rust_name() -> &'static str;
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap>;
}

/// A Rust → rut host answer — the encode half of the typed boundary: a
/// host-fn body's return (`register!`), a `Completer`'s answer.
/// Sealed: an embedder's own value crosses as [`OpaqueRef`] (minted
/// inline) or as `Hosted<T>` (minted at the take). [`Answer::SHAPE`]
/// is what the boot join compares against the rut row; `declared` is
/// the thunk's own return row at the call — the write goes under it
/// (L5d), as the read side already decodes under it.
pub trait Answer: sealed::Sealed {
    /// The binding's shape — the structural spelling the boot join
    /// compares against the rut row. No host signature names an
    /// anonymous type by id.
    const SHAPE: Shape;
    /// Rust → rut: build a slot that owns its references, written
    /// under `declared` (the row the call answers). The returned
    /// slot's reference count — if any — belongs to the caller.
    fn into_slot(self, vm: &mut Vm, declared: TypeId) -> Result<Slot, Trap>;
}

/// check the declared type's kind; a mismatch is a trap naming both sides
pub(crate) fn expect_kind(vm: &Vm, slot: Slot, declared: TypeId, rust: &str) -> Result<(), Trap> {
    let bad = |m: String| {
        Trap::new(
            TrapKind::Invalid,
            format!(
                "boundary: got `{}` where `{rust}` binds: {m}",
                vm.program().type_name(declared)
            ),
        )
    };
    if unsafe { slot.r.is_null() }
        && !matches!(
            vm.program().types.kind(declared),
            TyKind::Prim(_) | TyKind::Nil
        )
    {
        // a null ref slot only ever binds a primitive (or nil)
        return Err(bad("nil does not bind a reference type".into()));
    }
    match vm.program().types.kind(declared) {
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
            if vm.program().types.type_at(declared).name.id == rut_ir::sym::TUPLE =>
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
            // SAFETY: the block lives as long as the cell (arg retention),
            // and the window base adds its offset
            unsafe { std::slice::from_raw_parts(d.blk.data(1), d.blk.len as usize) }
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
        impl sealed::Sealed for $t {}
        impl Ret for $t {
            fn rust_name() -> &'static str {
                $name
            }
            fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
                expect_kind(vm, slot, declared, $name)?;
                narrow_i64::<$t>(unsafe { slot.i }, $name)
            }
        }
        impl Answer for $t {
            const SHAPE: Shape = Shape::elem($ty);
            #[inline] // crossing-fastpath phase 2: hot read/into_slot impls
            fn into_slot(self, _vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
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
impl sealed::Sealed for u64 {}
impl Ret for u64 {
    fn rust_name() -> &'static str {
        "u64"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "u64")?;
        Ok(unsafe { slot.i } as u64)
    }
}
impl Answer for u64 {
    const SHAPE: Shape = Shape::elem(TY_U64);
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        Ok(Slot::int(self as i64))
    }
}

impl sealed::Sealed for f64 {}
impl Ret for f64 {
    fn rust_name() -> &'static str {
        "f64"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "f64")?;
        Ok(slot.as_f64())
    }
}
impl Answer for f64 {
    const SHAPE: Shape = Shape::elem(TY_F64);
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        Ok(Slot::float(self))
    }
}

impl sealed::Sealed for f32 {}
impl Ret for f32 {
    fn rust_name() -> &'static str {
        "f32"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "f32")?;
        Ok(slot.as_f64() as f32)
    }
}
impl Answer for f32 {
    const SHAPE: Shape = Shape::elem(TY_F32);
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        Ok(Slot::float(self as f64))
    }
}

impl sealed::Sealed for bool {}
impl Ret for bool {
    fn rust_name() -> &'static str {
        "bool"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "bool")?;
        Ok(slot.as_bool())
    }
}
impl Answer for bool {
    const SHAPE: Shape = Shape::elem(TY_BOOL);
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        Ok(Slot::bool(self))
    }
}

impl sealed::Sealed for () {}
impl Ret for () {
    fn rust_name() -> &'static str {
        "()"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "()")?;
        let _ = slot;
        Ok(())
    }
}
impl Answer for () {
    const SHAPE: Shape = Shape::elem(TY_NIL);
    #[inline] // hot lane
    fn into_slot(self, _vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        Ok(Slot::int(0)) // nil is the zero word
    }
}

/// owned copy — the explicit "I keep this data"
impl sealed::Sealed for String {}
impl Ret for String {
    fn rust_name() -> &'static str {
        "String"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "String")?;
        Ok(cell_of(slot).as_str().to_string())
    }
}
impl Answer for String {
    const SHAPE: Shape = Shape::elem(TY_STR);
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        vm.heap().alloc_str(self)
    }
}

/// owned copy — the explicit "I keep this data"
impl sealed::Sealed for Vec<u8> {}
impl Ret for Vec<u8> {
    fn rust_name() -> &'static str {
        "Vec<u8>"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "Vec<u8>")?;
        Ok(cell_of(slot).bytes_copy())
    }
}
impl Answer for Vec<u8> {
    const SHAPE: Shape = Shape::elem(TY_BYTES);
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        vm.heap().alloc_bytes(self)
    }
}

impl sealed::Sealed for OpaqueRef {}
impl Ret for OpaqueRef {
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
        Ok(vm.heap().opaque_handle(p))
    }
}
impl Answer for OpaqueRef {
    const SHAPE: Shape = Shape::elem(TY_OPAQUE);
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm, _declared: TypeId) -> Result<Slot, Trap> {
        let _ = vm;
        // TRANSFER: the handle's reference count becomes the slot's —
        // `mem::forget` skips the Drop release (crossing-ownership law)
        let p = self.ptr();
        std::mem::forget(self);
        Ok(Slot { r: p })
    }
}

impl<T: 'static> sealed::Sealed for Opaque<T> {}
impl<T: 'static> Ret for Opaque<T> {
    fn rust_name() -> &'static str {
        "Opaque"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        expect_kind(vm, slot, declared, "Opaque")?;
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
impl<T: 'static> Answer for Opaque<T> {
    const SHAPE: Shape = Shape::elem(TY_OPAQUE);
    #[inline] // hot lane
    fn into_slot(self, vm: &mut Vm, declared: TypeId) -> Result<Slot, Trap> {
        self.handle().clone().into_slot(vm, declared)
    }
}

/// A crossing `?T` read NIL-FLATTENED: the null slot is `None`, a
/// some-slot's payload (the ONE reader, `engine::opt_payload` — the
/// downcast alias answers its held slot, a one-field record its field
/// 0) decodes as `T` under the element's own type. This is the typed
/// twin of `slot_to_value`'s `TyKind::Opt` arm, so `(?T, err)` entry
/// returns decode positionally as `(Option<T>, String)`; the caller's
/// convention (exactly one of the two channels meaningful) lives with
/// the caller.
///
/// The write direction is [`Answer`]: the shape is `?T` over `T`'s own
/// shape — a Some mints the one-slot opt box under the DECLARED `?T`
/// row (the payload's own reference transfers into field 0,
/// `alloc_opt_value` stores the raw word, the box's rc becomes the
/// register's), and a None is the flat nil, the zero word. A `declared`
/// that is not the `Opt` kind traps naming both sides — the mirror of
/// `from_slot`'s check.
impl<T: sealed::Sealed> sealed::Sealed for Option<T> {}
impl<T: Ret> Ret for Option<T> {
    fn rust_name() -> &'static str {
        std::any::type_name::<Self>()
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        let elem = match vm.program().types.kind(declared) {
            TyKind::Opt { elem } => *elem,
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "boundary: `{}` is not the option `{}` binds",
                        vm.program().type_name(declared),
                        Self::rust_name()
                    ),
                ))
            }
        };
        if unsafe { slot.r.is_null() } {
            return Ok(None); // the flat nil: zero bits, no box
        }
        let inner = opt_payload(slot)?;
        Ok(Some(T::from_slot(vm, inner, elem)?))
    }
}
impl<T: Answer> Answer for Option<T> {
    const SHAPE: Shape = Shape::opt(T::SHAPE);
    fn into_slot(self, vm: &mut Vm, declared: TypeId) -> Result<Slot, Trap> {
        let elem = match vm.program().types.kind(declared) {
            TyKind::Opt { elem } => *elem,
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "boundary: `{}` is not the option `{}` answers",
                        vm.program().type_name(declared),
                        std::any::type_name::<Self>()
                    ),
                ))
            }
        };
        match self {
            None => Ok(Slot::int(0)), // the miss: the flat nil (the zero)
            Some(v) => {
                let raw = v.into_slot(vm, elem)?;
                vm.heap().alloc_opt_value(declared, raw)
            }
        }
    }
}

/// tuples cross field-by-field — the record cell's own
/// field types drive each element's conversion
macro_rules! tuple_ret {
    ($($n:ident),+) => {
        impl<$($n: sealed::Sealed),+> sealed::Sealed for ($($n,)+) {}
        impl<$($n: Ret),+> Ret for ($($n,)+) {
            fn rust_name() -> &'static str { std::any::type_name::<Self>() }
            fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
                use rut_ir::types::TyKind;
                let rust = <Self as Ret>::rust_name();
                let TyKind::Struct { fields } = vm.program().types.kind(declared) else {
                    return Err(Trap::new(
                        TrapKind::Invalid,
                        format!("boundary: `{}` is not the record `{rust}` binds", vm.program().type_name(declared)),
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

/// The answer half of the tuple crossing: the shape is
/// `Shape::tuple(&[A1::SHAPE, ..])` — the structural spelling the boot
/// join compares — and the write encodes each member under its field's
/// own type (the DECLARED row drives the write, L5d), minting the
/// record cell.
macro_rules! tuple_answer {
    ($($n:ident),+) => {
        impl<$($n: Answer),+> Answer for ($($n,)+) {
            const SHAPE: Shape = Shape::tuple(&[$($n::SHAPE),+]);
            fn into_slot(self, vm: &mut Vm, declared: TypeId) -> Result<Slot, Trap> {
                #[allow(non_snake_case)]
                let ($($n,)+) = self;
                let want: usize = 0 $(+ { let _ = stringify!($n); 1 })+;
                let fields = match vm.program().types.kind(declared) {
                    rut_ir::types::TyKind::Struct { fields } if fields.len() == want => {
                        fields.iter().map(|f| f.ty).collect::<Vec<_>>()
                    }
                    _ => {
                        return Err(Trap::new(
                            TrapKind::Invalid,
                            format!(
                                "boundary: `{}` is not the {}-field record `{}` answers",
                                vm.program().type_name(declared),
                                want,
                                std::any::type_name::<Self>()
                            ),
                        ))
                    }
                };
                // encode each member under its field's type, in order
                let mut fts = fields.into_iter();
                let mut slots = Vec::with_capacity(want);
                $(
                    slots.push(
                        $n.into_slot(vm, fts.next().expect("arity checked above"))?,
                    );
                )+
                vm.heap().alloc_record(declared, slots)
            }
        }
    };
}

tuple_answer!(A1);
tuple_answer!(A1, A2);
tuple_answer!(A1, A2, A3);
tuple_answer!(A1, A2, A3, A4);
tuple_answer!(A1, A2, A3, A4, A5);
tuple_answer!(A1, A2, A3, A4, A5, A6);
tuple_answer!(A1, A2, A3, A4, A5, A6, A7);
tuple_answer!(A1, A2, A3, A4, A5, A6, A7, A8);

/// The whole crossing as one Rust value — the POSITIONAL decode (the
/// survey §4.2 driver result): a pair return arrives as `Value::Tuple`,
/// its `?T` component already nil-flattened (`Value::Nil` / the payload's
/// value), so a host reading the raw shape — the run envelope's decoder,
/// generic tooling — reads the err convention off the second component
/// without naming `T` in its type. `slot_to_value` IS the read; `Value`
/// never answers (no `Answer` impl): a decode-only shape has nothing
/// to derive a boot-join shape from.
impl sealed::Sealed for Value {}
impl Ret for Value {
    fn rust_name() -> &'static str {
        "Value"
    }
    fn from_slot(vm: &Vm, slot: Slot, declared: TypeId) -> Result<Self, Trap> {
        Ok(crate::host::convert::slot_to_value(
            slot,
            declared,
            vm.program(),
            vm.heap(),
        ))
    }
}
