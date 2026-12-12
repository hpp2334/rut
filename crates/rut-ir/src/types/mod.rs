//! RutType descriptors — every value's type exists at runtime;
//! kind + field tables drive `is`, dispatch, and serialization.
//! Type ids are program-global (single-module link in v1; rebase lands with multi-module linking).

mod kind;
mod table;

pub use kind::{FieldInfo, FieldVis, PrimTy, Repr, RutType, TyKind, TypeId};
pub use table::{
    arr_elem_repr, TypeTable, HOST_BOX_TID, TY_BOOL, TY_BYTES, TY_ERR, TY_F32, TY_F64, TY_I16,
    TY_I32, TY_I64, TY_I8, TY_NIL, TY_OPAQUE, TY_OPT_BYTES, TY_OPT_OPAQUE, TY_OPT_STR, TY_STR,
    TY_U16, TY_U32, TY_U64, TY_U8,
};

#[cfg(test)]
mod tests;
