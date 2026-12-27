//! Compiler-lowered numeric methods: the integer primitives' method surface
//! (`wrapping_*`, `saturating_*`, `checked_*`) typechecked inline; the
//! lowering pass expands them into typed ops.

use super::*;
use crate::pkg::state::TypeComposing;

pub(crate) mod api;
pub(crate) mod launcher;

pub(crate) fn intrinsic_name(i: Intrinsic) -> &'static str {
    use Intrinsic::*;
    match i {
        WrappingAdd => "wrapping_add",
        WrappingSub => "wrapping_sub",
        WrappingMul => "wrapping_mul",
        WrappingShl => "wrapping_shl",
        SaturatingAdd => "saturating_add",
        SaturatingSub => "saturating_sub",
        SaturatingMul => "saturating_mul",
        CheckedAdd => "checked_add",
        CheckedSub => "checked_sub",
        CheckedMul => "checked_mul",
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_intrinsic_method(
        &mut self,
        i: Intrinsic,
        recv_ty: TypeId,
        rhs: ExprRef,
        name: IdentId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let ty = self.compile_intrinsic_method_inner(i, recv_ty, rhs, sp)?;
        self.note_builtin_target(name);
        Ok(ty)
    }

    fn compile_intrinsic_method_inner(
        &mut self,
        i: Intrinsic,
        recv_ty: TypeId,
        rhs: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let who = intrinsic_name(i);
        self.int_method_operands(recv_ty, rhs, sp, who)?;
        match i {
            Intrinsic::CheckedAdd | Intrinsic::CheckedSub | Intrinsic::CheckedMul => {
                Ok(TypeComposing::tuple(vec![recv_ty, TY_BOOL])
                    .intern(&mut self.compile.types, &mut self.compile.names))
            }
            _ => Ok(recv_ty),
        }
    }

    fn int_method_operands(
        &mut self,
        recv_ty: TypeId,
        rhs: ExprRef,
        sp: ModuleFileSpan,
        who: &str,
    ) -> TcResult<()> {
        if self.compile.types.is_err(recv_ty) {
            return Err(());
        }
        match self.compile.types.table().kind(recv_ty) {
            TyKind::Prim(p) if p.is_int() => {}
            _ => {
                self.compile.build.err(
                    sp,
                    format!(
                        "{who} needs an integer receiver — found `{}`",
                        self.ty_name(recv_ty)
                    ),
                );
                return Err(());
            }
        }
        let t2 = self.compile_expr(rhs, Some(recv_ty))?;
        if t2 != recv_ty && !self.compile.types.is_err(t2) {
            self.compile.build.err(
                sp,
                format!(
                    "{who} operands must have the same type (`{}` vs `{}`)",
                    self.ty_name(recv_ty),
                    self.ty_name(t2)
                ),
            );
            return Err(());
        }
        Ok(())
    }
}
