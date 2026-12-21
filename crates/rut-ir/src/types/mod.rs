//! RutType descriptors — every value's type exists at runtime;
//! kind + field tables drive `is`, dispatch, and serialization.
//! A [`TypeId`] is ONE packed `(scope, local)` scalar and the table is
//! scope blocks: `blocks[scope][local]`, the same ids from checker to
//! machine.

mod boot;
mod eq;
mod kind;
mod layout;
mod prim;
mod table;
pub use boot::{
    HOST_BOX_TID, TY_BOOL, TY_BYTES, TY_ERR, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL,
    TY_OPAQUE, TY_OPT_BYTES, TY_OPT_OPAQUE, TY_OPT_STR, TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
};
pub use eq::{EqLaw, OptLaw};
pub use kind::{FieldInfo, FieldVis, Inst, RutType, TyKind};
pub use prim::{ElemRepr, PrimTy, Repr, TypeId};
pub use table::{Block, TypeTable, BOOT_LEN};
