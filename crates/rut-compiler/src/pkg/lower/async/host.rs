//! Host async call lowering (D18): the four host family thunks and the
//! future cell.

use super::super::*;
use crate::keyed::{HostAsyncPart, NodeKey};

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_host_future(
        &mut self,
        decl: &NodeKey,
        params: Vec<TypeId>,
        ret: TypeId,
        args: &[u16],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fut = self.ty(node_ty)?;
        let start = self.synth_host_family(decl, HostAsyncPart::Start, params, TY_OPAQUE)?;
        let poll = self.synth_host_family(decl, HostAsyncPart::Yield, vec![TY_OPAQUE], TY_I32)?;
        let take = self.synth_host_family(decl, HostAsyncPart::Take, vec![TY_OPAQUE], ret)?;
        let cancel =
            self.synth_host_family(decl, HostAsyncPart::Cancel, vec![TY_OPAQUE], TY_NIL)?;
        let cell = self.new_reg(TY_OPAQUE);
        let (argv_off, argc) = self.pool_args(args);
        self.emit(
            rut_ir::ops::Op::Call {
                func: start,
                argv_off,
                argc,
                dst: cell,
            },
            sp,
        );
        let dst = self.new_reg(fut);
        self.emit(
            rut_ir::ops::Op::HostFuture {
                dst,
                cell,
                poll,
                take,
                cancel,
            },
            sp,
        );
        self.code.set_last_reg(dst);
        Ok(fut)
    }
}
