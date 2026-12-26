//! The async call shape — the ONE door every async call site lowers
//! through (`call/free.rs`, `call/foreign.rs`, `call/method.rs`,
//! `call/trait_static.rs`, `call/qualified.rs`,
//! `call/foreign_generic.rs`): pool the arguments, allocate the
//! destination, emit ONE `Op::MakeFuture` (or its interface twin), and
//! answer `Future<ret>`. The call compiles nothing itself — the body
//! is the callee's own, minted by the monomorphization queue like any
//! other body.

use super::*;
use crate::pkg::state::TypeComposing;

/// The async call shape: `func` is the callee's (instantiation's) fn
/// id, `args` the argument registers in the callee's parameter order,
/// `ret` the callee's return type — the future's element. The call's
/// value is the cold `Future<ret>` cell.
pub(crate) fn make_future(
    c: &mut FnCompiler,
    func: u32,
    args: &[u16],
    ret: TypeId,
    sp: ModuleFileSpan,
) -> TypeId {
    let fut_ty = TypeComposing::future(ret).intern(c.types, c.names);
    let dst = c.new_reg(fut_ty);
    let (argv_off, argc) = c.pool_args(args);
    c.emit(
        Op::MakeFuture {
            dst,
            func,
            argv_off,
            argc,
        },
        sp,
    );
    c.code.set_last_reg(dst);
    fut_ty
}

/// The interface twin: `slot` is the interface member's designated slot
/// — the VM reads the body's fn id from `vtables[recv_ty][slot]` by
/// `CallI`'s receiver law. `recv` is the receiver register; the pooled
/// span is `[recv, args..]` (the member's full signature, receiver
/// first — the one-signature law).
pub(crate) fn make_future_i(
    c: &mut FnCompiler,
    recv: u16,
    slot: u32,
    args: &[u16],
    ret: TypeId,
    sp: ModuleFileSpan,
) -> TypeId {
    let fut_ty = TypeComposing::future(ret).intern(c.types, c.names);
    let dst = c.new_reg(fut_ty);
    let (argv_off, argc) = c.pool_recv_args(recv, args);
    c.emit(
        Op::MakeFutureI {
            dst,
            slot,
            argv_off,
            argc,
        },
        sp,
    );
    c.code.set_last_reg(dst);
    fut_ty
}
