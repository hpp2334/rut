//! Operators (equal widths, traps by default): the binary operators, the
//! short-circuit forms, and the optional compare — typecheck only.

use super::*;
use crate::pkg::state::TcResult;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_binary(
        &mut self,
        node: ExprRef,
        op: rut_ast::BinOp,
        lhs: ExprRef,
        rhs: ExprRef,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_binary_inner(node, op, lhs, rhs, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let kind = crate::typed::Kind::Binary {
            op: bin_kind(op),
            lhs: ch[0],
            rhs: ch[1],
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_binary_inner(
        &mut self,
        _node: ExprRef,
        op: rut_ast::BinOp,
        lhs: ExprRef,
        rhs: ExprRef,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        use rut_ast::BinOp::*;
        if matches!(op, And | Or) {
            return self.compile_shortcircuit(op, lhs, rhs, sp);
        }
        let seed = if matches!(op, Eq | Ne) {
            None
        } else {
            self.numeric_hint(expected)
        };
        let lt = self.compile_expr(lhs, seed)?;
        if !matches!(op, Eq | Ne) {
            self.demand_assert(lt, sp)?;
        }
        let rhs_is_nil = match rhs {
            ExprRef::Lit(lh) => matches!(lh.get(self.ast()).lit, Lit::Nil),
            _ => false,
        };
        let rhs_hint = match (op, self.compile.types.table().kind(lt).clone()) {
            (Eq | Ne, TyKind::Opt { .. }) => rhs_is_nil.then_some(lt),
            _ => Some(lt),
        };
        let rt_ = self.compile_expr(rhs, rhs_hint)?;
        if matches!(op, Eq | Ne) && rt_ != lt {
            if let TyKind::Opt { elem } = self.compile.types.table().kind(lt).clone() {
                if rt_ == elem {
                    self.demand_assert(lt, sp)?;
                }
            }
        }
        if lt != rt_ && !self.verdict_deferred(lt, rt_) {
            self.compile.build.err(
                sp,
                format!(
                    "operands must have equal width: `{}` vs `{}` — convert first",
                    self.ty_name(lt),
                    self.ty_name(rt_)
                ),
            );
            return Err(());
        }
        let ty = lt;
        match op {
            Eq | Ne => Ok(TY_BOOL),
            Lt | Gt | Le | Ge => {
                let prim = if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(_prim) = prim else {
                    if self.placeholder_head(ty) {
                        return Ok(TY_BOOL);
                    }
                    if !self.compile.types.is_err(ty) {
                        self.compile.build.err(
                            sp,
                            format!(
                                "ordering comparisons need numbers — `{}` has none",
                                self.ty_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                Ok(TY_BOOL)
            }
            Add | Sub | Mul | Div | Mod => {
                let prim = if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(_prim) = prim.filter(|p| p.is_int() || p.is_float()) else {
                    if self.placeholder_head(ty) {
                        return Ok(ty);
                    }
                    if !self.compile.types.is_err(ty) {
                        self.compile.build.err(
                            sp,
                            format!("arithmetic needs numbers — found `{}`", self.ty_name(ty)),
                        );
                    }
                    return Err(());
                };
                Ok(ty)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let prim = if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(_prim) = prim.filter(|p| p.is_int()) else {
                    if self.placeholder_head(ty) {
                        return Ok(ty);
                    }
                    if !self.compile.types.is_err(ty) {
                        self.compile.build.err(
                            sp,
                            format!(
                                "bit operations need integers — found `{}`",
                                self.ty_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                Ok(ty)
            }
            And | Or => unreachable!(),
        }
    }

    pub(crate) fn compile_shortcircuit(
        &mut self,
        op: rut_ast::BinOp,
        lhs: ExprRef,
        rhs: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let lt = self.compile_expr(lhs, Some(TY_BOOL))?;
        if lt != TY_BOOL && !self.compile.types.is_err(lt) && !self.placeholder_head(lt) {
            self.compile.build.err(
                sp,
                format!(
                    "`&&`/`||` need `bool` operands, found `{}`",
                    self.ty_name(lt)
                ),
            );
        }
        let rt_ = self.compile_expr(rhs, Some(TY_BOOL))?;
        if rt_ != TY_BOOL && !self.compile.types.is_err(rt_) && !self.placeholder_head(rt_) {
            self.compile.build.err(
                sp,
                format!(
                    "`&&`/`||` need `bool` operands, found `{}`",
                    self.ty_name(rt_)
                ),
            );
        }
        let _ = op;
        Ok(TY_BOOL)
    }
}

pub(crate) fn bin_kind(op: rut_ast::BinOp) -> crate::typed::BinKind {
    use rut_ast::BinOp::*;
    match op {
        Add => crate::typed::BinKind::Add,
        Sub => crate::typed::BinKind::Sub,
        Mul => crate::typed::BinKind::Mul,
        Div => crate::typed::BinKind::Div,
        Mod => crate::typed::BinKind::Mod,
        Eq => crate::typed::BinKind::Eq,
        Ne => crate::typed::BinKind::Ne,
        Lt => crate::typed::BinKind::Lt,
        Gt => crate::typed::BinKind::Gt,
        Le => crate::typed::BinKind::Le,
        Ge => crate::typed::BinKind::Ge,
        And => crate::typed::BinKind::And,
        Or => crate::typed::BinKind::Or,
        BitAnd => crate::typed::BinKind::BitAnd,
        BitOr => crate::typed::BinKind::BitOr,
        BitXor => crate::typed::BinKind::BitXor,
        Shl => crate::typed::BinKind::Shl,
        Shr => crate::typed::BinKind::Shr,
    }
}
