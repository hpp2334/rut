//! Function-value calls.

use super::super::*;
use super::method::opt_reg;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_fn_value_call(
        &mut self,
        node_ty: &TypeKey,
        args: &[u16],
        fn_callee_reg: Option<u16>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let freg = fn_callee_reg.ok_or(())?;
        let ret_ty = self.ty(node_ty)?;
        let dst = if ret_ty == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret_ty))
        };
        let (argv_off, argc) = self.pool_args(args);
        self.emit(
            rut_ir::ops::Op::CallFn {
                fval: freg,
                argv_off,
                argc,
                dst: opt_reg(dst),
            },
            sp,
        );
        Ok(ret_ty)
    }
}
