//! Await lowering (D18): one park op over the future cell.

use super::super::*;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_await(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        operand: IrNode,
        elem: &TypeKey,
    ) -> TcResult<TypeId> {
        let _ = self.lower_expr(ir, operand)?;
        let fut = self.code.last_reg();
        let elem_ty = self.ty(elem)?;
        let ans = self.new_reg(elem_ty);
        self.emit(Op::Await { fut, dst: ans }, ir.span(node));
        self.code.set_last_reg(ans);
        Ok(elem_ty)
    }
}
