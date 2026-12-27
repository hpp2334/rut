//! The async call shape: the call's value is the cold `Future<T>` cell
//! (typecheck only; lowering emits `MakeFuture`/`MakeFutureI`).

use super::*;
use crate::pkg::state::TypeComposing;

pub(crate) fn make_future(c: &mut FnCompiler, ret: TypeId) -> TypeId {
    TypeComposing::future(ret).intern(c.types, c.names)
}

pub(crate) fn make_future_i(c: &mut FnCompiler, ret: TypeId) -> TypeId {
    TypeComposing::future(ret).intern(c.types, c.names)
}
