//! RutType descriptors — every value's type exists at runtime;
//! kind + field tables drive `is`, dispatch, and serialization.
//! A [`TypeId`] is a row's index into the ONE type table and the table
//! is the one layout: `rows[id]`, the same ids from checker to machine.

mod boot;
mod eq;
mod kind;
mod prim;
mod table;
pub(crate) use self::boot::*;
pub(crate) use kind::{FieldInfo, FieldVis, RutType, TyKind};
pub(crate) use prim::{PrimTy, TypeId};
pub(crate) use table::{TypeTable, BOOT_LEN};
