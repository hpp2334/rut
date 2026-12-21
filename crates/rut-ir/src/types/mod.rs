//! RutType descriptors — every value's type exists at runtime;
//! kind + field tables drive `is`, dispatch, and serialization.
//! A [`TypeId`] is ONE packed `(scope, local)` scalar and the table is
//! scope blocks: `blocks[scope][local]`, the same ids from checker to
//! machine.

mod boot;
mod crossing;
mod eq;
mod kind;
mod layout;
mod prim;
mod table;
pub use boot::{
    opt_row, CROSSING_ELEMS, OPT_ROWS, TY_BOOL, TY_BYTES, TY_ERR, TY_F32, TY_F64, TY_I16, TY_I32,
    TY_I64, TY_I8, TY_NIL, TY_OPAQUE, TY_OPT_BOOL, TY_OPT_BYTES, TY_OPT_F32, TY_OPT_F64,
    TY_OPT_I16, TY_OPT_I32, TY_OPT_I64, TY_OPT_I8, TY_OPT_OPAQUE, TY_OPT_STR, TY_OPT_U16,
    TY_OPT_U32, TY_OPT_U64, TY_OPT_U8, TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
};
pub use crossing::{Node, Shape, SHAPE_CAP};
pub use eq::{EqLaw, OptLaw};
pub use kind::{FieldInfo, FieldVis, Inst, RutType, TyKind};
pub use prim::{ElemRepr, PrimTy, Repr, TypeId};
pub use table::{Block, TypeTable, BOOT_LEN};
