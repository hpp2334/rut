use super::kind::TyKind;
use super::table::TypeTable;

pub use crate::id::TypeId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimTy {
    U8,
    U16,
    U32,
    U64,
    I8,
    I16,
    I32,
    I64,
    F32,
    F64,
    Bool,
}

impl PrimTy {
    pub fn is_int(self) -> bool {
        !matches!(self, PrimTy::F32 | PrimTy::F64 | PrimTy::Bool)
    }
    pub fn is_float(self) -> bool {
        matches!(self, PrimTy::F32 | PrimTy::F64)
    }
    pub fn is_unsigned(self) -> bool {
        matches!(self, PrimTy::U8 | PrimTy::U16 | PrimTy::U32 | PrimTy::U64)
    }
    pub fn name(self) -> &'static str {
        match self {
            PrimTy::U8 => "u8",
            PrimTy::U16 => "u16",
            PrimTy::U32 => "u32",
            PrimTy::U64 => "u64",
            PrimTy::I8 => "i8",
            PrimTy::I16 => "i16",
            PrimTy::I32 => "i32",
            PrimTy::I64 => "i64",
            PrimTy::F32 => "f32",
            PrimTy::F64 => "f64",
            PrimTy::Bool => "bool",
        }
    }
    /// Stable wire code for the typed bytecode — the VM no
    /// longer needs the type table to execute a scalar op.
    pub fn to_u8(self) -> u8 {
        match self {
            PrimTy::U8 => 0,
            PrimTy::U16 => 1,
            PrimTy::U32 => 2,
            PrimTy::U64 => 3,
            PrimTy::I8 => 4,
            PrimTy::I16 => 5,
            PrimTy::I32 => 6,
            PrimTy::I64 => 7,
            PrimTy::F32 => 8,
            PrimTy::F64 => 9,
            PrimTy::Bool => 10,
        }
    }
    pub(crate) fn from_u8(b: u8) -> Option<PrimTy> {
        Some(match b {
            0 => PrimTy::U8,
            1 => PrimTy::U16,
            2 => PrimTy::U32,
            3 => PrimTy::U64,
            4 => PrimTy::I8,
            5 => PrimTy::I16,
            6 => PrimTy::I32,
            7 => PrimTy::I64,
            8 => PrimTy::F32,
            9 => PrimTy::F64,
            10 => PrimTy::Bool,
            _ => return None,
        })
    }

    /// Machine payload width in bytes — the primitive-optional element
    /// store's payload region rides this, as does the
    /// packed-array kind table in the VM heap.
    pub fn width(self) -> usize {
        match self {
            PrimTy::U8 | PrimTy::I8 | PrimTy::Bool => 1,
            PrimTy::U16 | PrimTy::I16 => 2,
            PrimTy::U32 | PrimTy::I32 | PrimTy::F32 => 4,
            PrimTy::U64 | PrimTy::I64 | PrimTy::F64 => 8,
        }
    }
}

/// Compact runtime representation of a value, resolved from its static
/// type at compile time and baked into ops ("the full table is
/// mechanical"). `Prim` carries the scalar machine kind, `Ref` marks a cell
/// handle needing retain/release, and `Any` is the conservative fallback
/// (untyped registers, nil, fn values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repr {
    Prim(PrimTy),
    Ref,
    Any,
    /// Array-element representation of a `[?prim]` backing (the
    /// primitive-optional store): the element lives in the block as a raw
    /// payload plus a nil tag — never as a cell. `ArrGet` yields a FRESH opt
    /// value (a minted one-slot cell the destination register owns);
    /// `ArrSet` takes a proper `?prim` value (cell or null) and encodes it
    /// into the raw store. No slot of this repr is retained or released by
    /// the element ops (the primitive-store tier).
    OptPrim(PrimTy),
    /// `ArrSet` form after the MakeOpt elision: `val` holds the RAW payload
    /// (the some-tag is implied by the op). The peephole folds
    /// `MakeOpt + ArrSet{OptPrim}` into this when the box feeds only the
    /// store — the box's identity is unobservable for a primitive payload
    /// (`?T == ?T` compares payloads).
    OptPrimRaw(PrimTy),
    /// `ArrGet` form after the deref fold: yields the RAW payload directly,
    /// with the nil tag trapping `NilDeref` — exactly the behavior of the
    /// `ArrGet + GetF{field 0}` pair it replaces, minus the mint.
    OptPrimLoad(PrimTy),
}

/// Wire-code bases for the opt-prim element forms: `base + PrimTy::to_u8`.
impl Repr {
    /// Wire codes for the non-primitive variants (primitive codes come from
    /// `PrimTy::to_u8`).
    pub(crate) const REF_CODE: u8 = 12;
    pub(crate) const ANY_CODE: u8 = 13;
    const OPT_PRIM_BASE: u8 = 14;
    const OPT_PRIM_RAW_BASE: u8 = 26;
    const OPT_PRIM_LOAD_BASE: u8 = 38;

    pub fn to_u8(self) -> u8 {
        match self {
            Repr::Prim(p) => p.to_u8(),
            Repr::Ref => Self::REF_CODE,
            Repr::Any => Self::ANY_CODE,
            Repr::OptPrim(p) => Self::OPT_PRIM_BASE + p.to_u8(),
            Repr::OptPrimRaw(p) => Self::OPT_PRIM_RAW_BASE + p.to_u8(),
            Repr::OptPrimLoad(p) => Self::OPT_PRIM_LOAD_BASE + p.to_u8(),
        }
    }

    pub(crate) fn from_u8(b: u8) -> Option<Repr> {
        match b {
            Self::REF_CODE => Some(Repr::Ref),
            Self::ANY_CODE => Some(Repr::Any),
            _ if (Self::OPT_PRIM_BASE..Self::OPT_PRIM_RAW_BASE).contains(&b) => {
                PrimTy::from_u8(b - Self::OPT_PRIM_BASE).map(Repr::OptPrim)
            }
            _ if (Self::OPT_PRIM_RAW_BASE..Self::OPT_PRIM_LOAD_BASE).contains(&b) => {
                PrimTy::from_u8(b - Self::OPT_PRIM_RAW_BASE).map(Repr::OptPrimRaw)
            }
            _ if b >= Self::OPT_PRIM_LOAD_BASE => {
                PrimTy::from_u8(b - Self::OPT_PRIM_LOAD_BASE).map(Repr::OptPrimLoad)
            }
            _ => PrimTy::from_u8(b).map(Repr::Prim),
        }
    }

    /// True when a slot of this representation is a retained cell handle.
    /// The opt-prim element forms are NOT: the raw store holds payloads and
    /// tags, and the ops that carry these reprs own their (non-)rc discipline
    /// explicitly.
    pub fn is_ref(self) -> bool {
        matches!(self, Repr::Ref)
    }

    /// The primitive payload of an opt-prim element form, if this is one.
    pub fn opt_prim(self) -> Option<PrimTy> {
        match self {
            Repr::OptPrim(p) | Repr::OptPrimRaw(p) | Repr::OptPrimLoad(p) => Some(p),
            _ => None,
        }
    }
}

/// The element representation an ARRAY op bakes for `elem` (the
/// primitive-store tier): a `[?prim]` backing stores raw payloads + nil
/// tags, so its element ops carry the `OptPrim` form; every other element
/// keeps the plain `repr_of` (reference payloads stay cell-backed slots).
/// The verifier checks array-op reprs against THIS resolution, and the
/// deref-fold/elision peepholes may further refine GETs to `OptPrimLoad` and
/// SETs to `OptPrimRaw` (same payload prim — the verifier accepts the
/// refinement, never a payload change).
pub fn arr_elem_repr(table: &TypeTable, elem: TypeId) -> Repr {
    // the poison element (unreachable in clean runs — nothing mints
    // `Err` yet): no array backing to resolve, the honest degrade is
    // the `Any` fallback
    if matches!(table.kind(elem), TyKind::Err) {
        return Repr::Any;
    }
    if let TyKind::Opt { elem: inner } = table.kind(elem) {
        if let TyKind::Prim(p) = table.kind(*inner) {
            return Repr::OptPrim(*p);
        }
    }
    table.repr_of(elem)
}
