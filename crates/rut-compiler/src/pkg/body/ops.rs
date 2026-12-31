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
        let rhs_sp = self.at_any(rhs.any());
        let saved_peel = if matches!(op, Eq | Ne) {
            rhs_hint.map(|want| self.env.suspend_peel(want, rhs_sp))
        } else {
            None
        };
        let compiled_rhs = self.compile_expr(rhs, rhs_hint);
        if let Some(saved) = saved_peel {
            self.env.restore_suspend_peel(saved);
        }
        let rt_ = compiled_rhs?;
        if lt != rt_ && !self.verdict_deferred(lt, rt_) {
            let future = self
                .compile
                .types
                .future_elem(lt)
                .map(|e| (lt, e))
                .or_else(|| self.compile.types.future_elem(rt_).map(|e| (rt_, e)));
            if let Some((fty, elem)) = future {
                self.compile.build.err(
                    sp,
                    format!(
                        "operands cannot mix `{}` and `{}` — `{}` is a cold future; `await` it to get `{}`, or `launch_future` it",
                        self.ty_name(lt),
                        self.ty_name(rt_),
                        self.ty_name(fty),
                        self.ty_name(elem)
                    ),
                );
                return Err(());
            }
            let lprim = self.prim_kind(lt);
            let rprim = self.prim_kind(rt_);
            let l_is_number = lprim.is_some_and(|p| p.is_int() || p.is_float());
            let r_is_number = rprim.is_some_and(|p| p.is_int() || p.is_float());
            let l_is_int = lprim.is_some_and(|p| p.is_int());
            let r_is_int = rprim.is_some_and(|p| p.is_int());
            let lname = self.ty_name(lt);
            let rname = self.ty_name(rt_);
            let l_kind = self.compile.types.table().kind(lt).clone();
            let r_kind = self.compile.types.table().kind(rt_).clone();
            let l_is_nil = matches!(l_kind, TyKind::Nil);
            let r_is_nil = matches!(r_kind, TyKind::Nil);
            let l_is_opt = matches!(l_kind, TyKind::Opt { .. });
            let r_is_opt = matches!(r_kind, TyKind::Opt { .. });
            // `nil` compares with any nullable — accept `nil == ?T` and its mirror.
            if matches!(op, Eq | Ne) && ((l_is_nil && r_is_opt) || (r_is_nil && l_is_opt)) {
                return Ok(TY_BOOL);
            }
            let compare_mismatch = format!(
                "cannot compare `{lname}` with `{rname}` — operands must have the same type"
            );
            let msg = match op {
                Eq | Ne => {
                    let lt_opt = match &l_kind {
                        TyKind::Opt { elem } => Some(*elem),
                        _ => None,
                    };
                    let rt_opt = match &r_kind {
                        TyKind::Opt { elem } => Some(*elem),
                        _ => None,
                    };
                    if l_is_nil || r_is_nil {
                        let (other_opt, othername) = if l_is_nil {
                            (r_is_opt, rname.as_str())
                        } else {
                            (l_is_opt, lname.as_str())
                        };
                        if other_opt {
                            compare_mismatch
                        } else {
                            format!(
                                "`nil` compares only with a nullable — `{othername}` is not `?T`"
                            )
                        }
                    } else if lt_opt == Some(rt_) || rt_opt == Some(lt) {
                        "mixed optional compare — spell `p! == t` or compare the optional with `nil`"
                            .to_string()
                    } else {
                        compare_mismatch
                    }
                }
                Lt | Gt | Le | Ge => {
                    if l_is_nil || r_is_nil {
                        let (other_opt, othername) = if l_is_nil {
                            (r_is_opt, rname.as_str())
                        } else {
                            (l_is_opt, lname.as_str())
                        };
                        if other_opt {
                            compare_mismatch
                        } else {
                            format!(
                                "`nil` compares only with a nullable — `{othername}` is not `?T`"
                            )
                        }
                    } else {
                        compare_mismatch
                    }
                }
                Mod => {
                    if l_is_int && r_is_int {
                        format!(
                            "operands must have equal width: `{lname}` vs `{rname}` — convert first"
                        )
                    } else {
                        format!("`%` needs integers — found `{lname}` and `{rname}`")
                    }
                }
                Add | Sub | Mul | Div => {
                    if l_is_number && r_is_number {
                        format!(
                            "operands must have equal width: `{lname}` vs `{rname}` — convert first"
                        )
                    } else {
                        let offending = if !l_is_number { &lname } else { &rname };
                        format!("arithmetic needs numbers — found `{offending}`")
                    }
                }
                BitAnd | BitOr | BitXor | Shl | Shr => {
                    if l_is_int && r_is_int {
                        format!(
                            "operands must have equal width: `{lname}` vs `{rname}` — convert first"
                        )
                    } else {
                        format!(
                            "`{}` needs integers — found `{lname}` and `{rname}`",
                            op_spelling(op)
                        )
                    }
                }
                And | Or => unreachable!(),
            };
            self.compile.build.err(sp, msg);
            return Err(());
        }
        let ty = lt;
        match op {
            Eq | Ne => Ok(TY_BOOL),
            Lt | Gt | Le | Ge => {
                let prim = self.prim_kind(ty);
                let Some(_prim) = prim.filter(|p| p.is_int() || p.is_float()) else {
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
            Add | Sub | Mul | Div => {
                let prim = self.prim_kind(ty);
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
            Mod => {
                let prim = self.prim_kind(ty);
                let Some(_prim) = prim.filter(|p| p.is_int()) else {
                    if self.placeholder_head(ty) {
                        return Ok(ty);
                    }
                    if !self.compile.types.is_err(ty) {
                        self.compile.build.err(
                            sp,
                            format!("`%` needs integers — found `{}`", self.ty_name(ty)),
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

    fn prim_kind(&self, ty: TypeId) -> Option<PrimTy> {
        if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
            Some(*p)
        } else {
            None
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
                    "`&&`/`||` need `boolean` operands, found `{}`",
                    self.ty_name(lt)
                ),
            );
        }
        let rt_ = self.compile_expr(rhs, Some(TY_BOOL))?;
        if rt_ != TY_BOOL && !self.compile.types.is_err(rt_) && !self.placeholder_head(rt_) {
            self.compile.build.err(
                sp,
                format!(
                    "`&&`/`||` need `boolean` operands, found `{}`",
                    self.ty_name(rt_)
                ),
            );
        }
        let _ = op;
        Ok(TY_BOOL)
    }
}

fn op_spelling(op: rut_ast::BinOp) -> &'static str {
    use rut_ast::BinOp::*;
    match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Mod => "%",
        Eq => "==",
        Ne => "!=",
        Lt => "<",
        Gt => ">",
        Le => "<=",
        Ge => ">=",
        And => "&&",
        Or => "||",
        BitAnd => "&",
        BitOr => "|",
        BitXor => "^",
        Shl => "<<",
        Shr => ">>",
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
