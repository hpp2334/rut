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

/// What a slot holding a value of a type contains — resolved from the
/// static type by `TypeTable::repr_of` and baked into the field ops.
/// `Prim` carries the scalar machine kind, `Ref` marks a cell handle
/// needing retain/release, and `Any` is the unmanaged fallback
/// (untyped slots, nil, fn values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repr {
    Prim(PrimTy),
    Ref,
    Any,
}

impl Repr {
    /// True when a slot of this representation is a retained cell handle.
    pub fn is_ref(self) -> bool {
        matches!(self, Repr::Ref)
    }
}

/// How an array op's register meets one element of the backing — the
/// element type's own answer from `TypeTable::elem_of`, which the
/// peephole's one fold refines from `OptValue` to `OptRaw`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElemRepr {
    /// An ordinary backing (a slot store or a packed primitive): the
    /// register holds the element as a slot of its type's `Repr` —
    /// retain/release traffic iff that repr is `Ref`.
    Plain(Repr),
    /// A `[?p]` backing (the primitive-optional store: a raw payload
    /// plus a nil tag, no cells). The register holds a `?p` VALUE — a
    /// one-slot cell, or the null slot for nil. A read mints the cell
    /// (its single reference is the destination's); a store copies the
    /// payload out of the cell. Nothing else is retained or released.
    OptValue(PrimTy),
    /// A `[?p]` backing. The register holds the RAW `p` payload: a read
    /// traps `NilDeref` on a nil tag, a store writes some. No cell
    /// exists and nothing is retained or released.
    OptRaw(PrimTy),
}

impl ElemRepr {
    /// True for the two `[?p]` forms — both ride the
    /// primitive-optional store.
    pub fn is_opt(self) -> bool {
        matches!(self, ElemRepr::OptValue(_) | ElemRepr::OptRaw(_))
    }
}

impl std::fmt::Display for Repr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Repr::Prim(p) => f.write_str(p.name()),
            Repr::Ref => f.write_str("ref"),
            Repr::Any => f.write_str("any"),
        }
    }
}

impl std::fmt::Display for ElemRepr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ElemRepr::Plain(r) => write!(f, "{r}"),
            ElemRepr::OptValue(p) => write!(f, "opt({})", p.name()),
            ElemRepr::OptRaw(p) => write!(f, "raw({})", p.name()),
        }
    }
}
