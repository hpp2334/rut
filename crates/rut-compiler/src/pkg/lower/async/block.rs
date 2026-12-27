//! Async-block lowering (D18): the cold future cell and its captured child.

use super::super::*;
use crate::pkg::lower::frame;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_async_block(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        child: &ChildIr,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let captures = frame::captures(&child.ir);
        let (cap_regs, cap_specs) = self.parent_capture_plan(sp, &captures)?;
        let key = self.async_block_key(child);
        let fid = self.compile.build.body_slot(key.clone()).0;
        let fut_ty = self.ty(&ir.node(node).ty)?;
        let dst = self.new_reg(fut_ty);
        let (argv_off, argc) = self.pool_args(&cap_regs);
        self.emit(
            Op::MakeFuture {
                dst,
                func: fid,
                argv_off,
                argc,
            },
            sp,
        );
        self.code.set_last_reg(dst);
        self.compile
            .lower_child_body(&mut *self.frames, key, &child.ir, cap_specs)?;
        Ok(fut_ty)
    }
}
