pub(crate) use crate::vocab::TypeId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrimTy {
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
    pub(crate) fn is_int(self) -> bool {
        !matches!(self, PrimTy::F32 | PrimTy::F64 | PrimTy::Bool)
    }
    pub(crate) fn is_float(self) -> bool {
        matches!(self, PrimTy::F32 | PrimTy::F64)
    }
    pub(crate) fn is_unsigned(self) -> bool {
        matches!(self, PrimTy::U8 | PrimTy::U16 | PrimTy::U32 | PrimTy::U64)
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            PrimTy::U8 => "uint8",
            PrimTy::U16 => "uint16",
            PrimTy::U32 => "uint32",
            PrimTy::U64 => "uint64",
            PrimTy::I8 => "int8",
            PrimTy::I16 => "int16",
            PrimTy::I32 => "int32",
            PrimTy::I64 => "int64",
            PrimTy::F32 => "float32",
            PrimTy::F64 => "float64",
            PrimTy::Bool => "boolean",
        }
    }
}
