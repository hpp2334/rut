//! Interface method calls (D9/D10): the vtable slot form.

use super::super::*;
use super::method::opt_reg;
use crate::keyed::IfaceKey;

impl<'a, 'b> Lowerer<'a, 'b> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_interface_call(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        call: &CallIr,
        iface: &IfaceKey,
        method: u16,
        recv_reg: Option<u16>,
        args: &[u16],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = ir;
        let _ = node;
        let rreg = recv_reg.unwrap_or(NOREG);
        let iface_ty = self.ty(&TypeKey::IfaceObj(iface.clone()))?;
        let TyKind::IfaceObj { iface_id, .. } = *self.types.table().kind(iface_ty) else {
            return Err(());
        };
        let desc = self.types.iface(iface_id).clone();
        let m = desc.methods.get(method as usize).ok_or(())?;
        let ret_ty = m.ret;
        let is_async = call.facts.is_async || m.is_async;
        let slot = self.types.iface_slot(iface_id, method as u32).ok_or(())?;
        let dst = if ret_ty == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret_ty))
        };
        if is_async {
            let fut = self.ty(node_ty)?;
            let d = self.new_reg(fut);
            let (argv_off, argc) = self.pool_recv_args(rreg, args);
            self.emit(
                rut_ir::ops::Op::MakeFutureI {
                    dst: d,
                    slot,
                    argv_off,
                    argc,
                },
                sp,
            );
            self.code.set_last_reg(d);
            return Ok(fut);
        }
        let (argv_off, argc) = self.pool_recv_args(rreg, args);
        self.emit(
            rut_ir::ops::Op::CallI {
                slot,
                argv_off,
                argc,
                dst: opt_reg(dst),
            },
            sp,
        );
        Ok(ret_ty)
    }
}
