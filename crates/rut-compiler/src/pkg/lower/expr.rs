//! Expression lowering: literals, paths, operators, casts, index,
//! field, tuple, record, arrays, maps, f-strings.

use crate::pkg::state::numeric_prim;
use rut_ir::ops::*;
use rut_ir::program::ConstVal;

use super::*;

mod aggregate;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_lit(
        &mut self,
        lit: &LitVal,
        ty_key: TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let ty = self.ty(&ty_key)?;
        match lit {
            LitVal::Int(v, _) => {
                let mut bits = *v;
                if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
                    if p.is_float() {
                        let f = *v as f64;
                        bits = if ty == TY_F32 {
                            ((f as f32) as f64).to_bits()
                        } else {
                            f.to_bits()
                        };
                    }
                }
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                Ok(ty)
            }
            LitVal::Float(b, _) => {
                let bits = if ty == TY_F32 {
                    (f64::from_bits(*b) as f32 as f64).to_bits()
                } else {
                    *b
                };
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                Ok(ty)
            }
            LitVal::Bool(b) => {
                let reg = self.new_reg(ty);
                self.emit(
                    Op::ConstRaw {
                        dst: reg,
                        bits: *b as u64,
                    },
                    sp,
                );
                Ok(ty)
            }
            LitVal::Str(s) | LitVal::RawStr(s) => {
                let k = self.konst(ConstVal::Str(s.to_string()));
                let reg = self.new_reg(ty);
                self.emit(Op::Const { dst: reg, k }, sp);
                Ok(ty)
            }
            LitVal::Nil => {
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits: 0 }, sp);
                Ok(ty)
            }
        }
    }

    pub(crate) fn lower_path(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        plan: &PathPlan,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let node_ty = self.ty(&ir.node(node).ty)?;
        let _: TcResult<TypeId> = match plan {
            PathPlan::Local(local) => {
                let place = self.place(*local)?;
                let _ = self.read_local(place, sp)?;
                Ok(place.ty())
            }
            PathPlan::ConstBits { ty, bits, .. } => {
                let ty = self.ty(ty)?;
                let reg = self.new_reg(ty);
                self.emit(
                    Op::ConstRaw {
                        dst: reg,
                        bits: *bits,
                    },
                    sp,
                );
                Ok(ty)
            }
            PathPlan::ConstStr { ty, s, decl } => {
                let ty = self.ty(ty)?;
                let k = self.konst_module(decl.clone(), ConstVal::Str(s.to_string()));
                let reg = self.new_reg(ty);
                self.emit(Op::Const { dst: reg, k }, sp);
                Ok(ty)
            }
            PathPlan::EnumNew { ty, member } => {
                let ty = self.ty(ty)?;
                let reg = self.new_reg(ty);
                self.emit(
                    Op::EnumNew {
                        dst: reg,
                        ty,
                        member: *member,
                    },
                    sp,
                );
                Ok(ty)
            }
            PathPlan::FieldChain { head, hops } => {
                let place = self.place(*head)?;
                let mut cur = if place.cell().is_some() {
                    self.read_local(place, sp)?
                } else {
                    place.reg()
                };
                let mut cur_ty = place.ty();
                for hop in hops {
                    let fty = self.ty(&hop.ty)?;
                    let dst = self.new_reg(fty);
                    self.emit(
                        Op::GetF {
                            dst,
                            obj: cur,
                            field: hop.index,
                            repr: self.compile.types.table().repr_of(fty),
                        },
                        sp,
                    );
                    cur = dst;
                    cur_ty = fty;
                }
                Ok(cur_ty)
            }
            PathPlan::FnValue { key } => {
                let fty = self.ty(&ir.node(node).ty)?;
                let dst = self.new_reg(fty);
                let fid = self.body_fid(key, sp)?;
                let (argv_off, argc) = self.pool_args(&[]);
                self.emit(
                    Op::MakeClosure {
                        dst,
                        func: fid,
                        argv_off,
                        argc,
                    },
                    sp,
                );
                Ok(fty)
            }
            PathPlan::Defer => panic!("path plan deferred"),
        };
        // The walk's own return is the node type it recorded (a module const
        // without an annotation returns the default type even when its
        // literal emitted a string register); mirror it exactly.
        Ok(node_ty)
    }

    #[allow(clippy::too_many_arguments)] // field access carries its receiver facts
    pub(crate) fn lower_field(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        recv: IrNode,
        index: Option<u32>,
        field_ty: &TypeKey,
        recv_ty: &TypeKey,
        name: &rut_ir::Name,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let rty = self.lower_expr(ir, recv)?;
        let rreg = self.code.last_reg();
        let idx = index.unwrap_or_else(|| {
            let fields = match self.compile.types.table().kind(rty) {
                TyKind::Struct { fields } => fields,
                _ => panic!("open field {name:?} on {recv_ty:?}"),
            };
            fields
                .iter()
                .position(|f| f.name.id == name.id)
                .unwrap_or_else(|| panic!("open field {name:?} on {recv_ty:?}")) as u32
        });
        let fty = self.ty(field_ty)?;
        let dst = self.new_reg(fty);
        self.emit(
            Op::GetF {
                dst,
                obj: rreg,
                field: idx,
                repr: self.compile.types.table().repr_of(fty),
            },
            sp,
        );
        Ok(fty)
    }

    #[allow(clippy::too_many_arguments)] // index access carries its receiver facts
    pub(crate) fn lower_index(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        recv: IrNode,
        idx: IrNode,
        _recv_ty: &TypeKey,
        map: bool,
        slice: Option<SliceKindIr>,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let rt = self.lower_expr(ir, recv)?;
        let rreg = self.code.last_reg();
        if map {
            let TyKind::Map { val, .. } = *self.compile.types.table().kind(rt) else {
                return Err(());
            };
            let _ = self.lower_expr(ir, idx)?;
            let kreg = self.code.last_reg();
            let answer = self.ty(&TypeKey::Opt(Box::new(self.key(val))))?;
            let dst = self.new_reg(answer);
            let (argv_off, argc) = self.pool_args(&[kreg]);
            self.emit(
                Op::CallNat {
                    nat: Nat::TableGet,
                    recv: rreg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            return Ok(answer);
        }
        let _ = self.lower_expr(ir, idx)?;
        let ireg = self.code.last_reg();
        let Some(kind) = slice else {
            return Err(());
        };
        let elem = match kind {
            SliceKindIr::Array => match *self.compile.types.table().kind(rt) {
                TyKind::Array { elem } => elem,
                _ => return Err(()),
            },
            SliceKindIr::Str => TY_STR,
            SliceKindIr::Bytes => TY_U8,
        };
        let info = SliceInfo { source: kind, elem };
        let _ = self.emit_slice_get(rreg, ireg, &info, sp)?;
        Ok(elem)
    }

    pub(crate) fn lower_unary(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        op: UnKind,
        operand: IrNode,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let t = self.lower_expr(ir, operand)?;
        let out = match op {
            UnKind::Not => TY_BOOL,
            UnKind::Neg => t,
        };
        let src = self.code.last_reg();
        let dst = self.new_reg(out);
        let poison = self.compile.types.is_err(t);
        match op {
            UnKind::Neg => {
                let Some(prim) = (if let TyKind::Prim(p) = self.compile.types.table().kind(t) {
                    Some(*p)
                } else {
                    None
                }) else {
                    if poison {
                        return Ok(t);
                    }
                    return Err(());
                };
                self.emit(negop(prim, dst, src), sp);
            }
            UnKind::Not => {
                self.emit(Op::Not { dst, a: src }, sp);
            }
        }
        Ok(out)
    }

    fn lower_opt_cmp(
        &mut self,
        eq: bool,
        dst: u16,
        opt_ty: TypeId,
        a: u16,
        b: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let TyKind::Opt { elem: u } = self.compile.types.table().kind(opt_ty).clone() else {
            return Err(());
        };
        let law = match self.compile.types.table().eq_law_of(u) {
            EqLaw::Prim(p) => OptLaw::Prim(p),
            EqLaw::Str => OptLaw::Str,
            EqLaw::Bytes => OptLaw::Bytes,
            EqLaw::Ref => OptLaw::Ref,
            EqLaw::Opt => {
                self.lower_opt_chain(eq, dst, u, a, b, sp)?;
                return Ok(());
            }
        };
        self.emit(Op::OptCmp { eq, dst, a, b, law }, sp);
        self.code.set_last_reg(dst);
        Ok(())
    }

    fn lower_opt_chain(
        &mut self,
        eq: bool,
        dst: u16,
        v: TypeId,
        a: u16,
        b: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let null = self.emit_null(sp);
        let a_nil = self.new_reg(TY_BOOL);
        self.emit(
            Op::RefEq {
                eq: true,
                dst: a_nil,
                a,
                b: null,
            },
            sp,
        );
        let b_nil = self.new_reg(TY_BOOL);
        self.emit(
            Op::RefEq {
                eq: true,
                dst: b_nil,
                a: b,
                b: null,
            },
            sp,
        );
        let l_a_nil = self.code.new_lab();
        let l_a_present = self.code.new_lab();
        let l_one_nil = self.code.new_lab();
        let l_both = self.code.new_lab();
        let l_end = self.code.new_lab();
        self.br(a_nil, l_a_nil, l_a_present);
        self.code.bind_lab(l_a_nil);
        self.emit(
            Op::RefEq {
                eq,
                dst,
                a: b,
                b: null,
            },
            sp,
        );
        self.jmp(l_end);
        self.code.bind_lab(l_a_present);
        self.br(b_nil, l_one_nil, l_both);
        self.code.bind_lab(l_one_nil);
        self.emit(
            Op::ConstRaw {
                dst,
                bits: (!eq) as u64,
            },
            sp,
        );
        self.jmp(l_end);
        self.code.bind_lab(l_both);
        let repr = self.compile.types.table().repr_of(v);
        let pa = self.new_reg(v);
        self.emit(
            Op::GetF {
                dst: pa,
                obj: a,
                field: 0,
                repr,
            },
            sp,
        );
        let pb = self.new_reg(v);
        self.emit(
            Op::GetF {
                dst: pb,
                obj: b,
                field: 0,
                repr,
            },
            sp,
        );
        self.lower_opt_cmp(eq, dst, v, pa, pb, sp)?;
        self.code.set_last_reg(dst);
        self.code.bind_lab(l_end);
        Ok(())
    }

    pub(crate) fn lower_binary(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        op: BinKind,
        lhs: IrNode,
        rhs: IrNode,
    ) -> TcResult<TypeId> {
        use BinKind::*;
        let sp = ir.span(node);
        if matches!(op, And | Or) {
            let _ = self.lower_expr(ir, lhs)?;
            let lreg = self.code.last_reg();
            let dst = self.new_reg(TY_BOOL);
            let l_short = self.code.new_lab();
            let l_rhs = self.code.new_lab();
            let l_end = self.code.new_lab();
            if op == And {
                self.br(lreg, l_rhs, l_short);
            } else {
                self.br(lreg, l_short, l_rhs);
            }
            self.code.bind_lab(l_short);
            let short_reg = self.new_reg(TY_BOOL);
            let is_and = op == And;
            self.emit(
                Op::ConstRaw {
                    dst: short_reg,
                    bits: (!is_and) as u64,
                },
                sp,
            );
            self.emit(
                Op::Mov {
                    dst,
                    src: short_reg,
                },
                sp,
            );
            self.jmp(l_end);
            self.code.bind_lab(l_rhs);
            let _ = self.lower_expr(ir, rhs)?;
            self.emit(
                Op::Mov {
                    dst,
                    src: self.code.last_reg(),
                },
                sp,
            );
            self.code.bind_lab(l_end);
            let out = self.new_reg(TY_BOOL);
            self.emit(Op::Mov { dst: out, src: dst }, sp);
            return Ok(TY_BOOL);
        }
        let lt = self.lower_expr(ir, lhs)?;
        let lhs_reg = self.code.last_reg();
        let lhs_tid = self.code.typeid_tail();
        let lhs_mark = lhs_tid.filter(|(r, _)| *r == lhs_reg);
        // demand_assert: valid concrete operand is never Opt here
        if let TyKind::Opt { .. } = self.compile.types.table().kind(lt) {
            if !matches!(op, Eq | Ne) {
                return Err(());
            }
        }
        let _rt = self.lower_expr(ir, rhs)?;
        let rhs_reg = self.code.last_reg();
        let rhs_mark = self.code.typeid_tail().filter(|(r, _)| *r == rhs_reg);
        let rhs_is_nil = matches!(ir.node(rhs).kind, Kind::Lit { lit: LitVal::Nil });
        let ty = lt;
        match op {
            Eq | Ne => {
                let dst = self.new_reg(TY_BOOL);
                if let (Some((_, a)), Some((_, b))) = (lhs_mark, rhs_mark) {
                    if !self.compile.types.is_own_placeholder(a)
                        && !self.compile.types.is_own_placeholder(b)
                    {
                        let bits = (a == b) == (op == Eq);
                        self.emit(
                            Op::ConstRaw {
                                dst,
                                bits: bits as u64,
                            },
                            sp,
                        );
                        self.code.mark_cond_fold(dst, bits);
                        return Ok(TY_BOOL);
                    }
                }
                match self.compile.types.table().eq_law_of(ty) {
                    EqLaw::Prim(p) => {
                        let cop = if op == Eq { CmpOp::Eq } else { CmpOp::Ne };
                        self.emit(cmpop(cop, p, dst, lhs_reg, rhs_reg), sp);
                    }
                    EqLaw::Str => {
                        self.emit(
                            Op::StrCmp {
                                eq: op == Eq,
                                dst,
                                a: lhs_reg,
                                b: rhs_reg,
                            },
                            sp,
                        );
                    }
                    EqLaw::Bytes => {
                        self.emit(
                            Op::ArrayCmp {
                                eq: op == Eq,
                                dst,
                                a: lhs_reg,
                                b: rhs_reg,
                            },
                            sp,
                        );
                    }
                    EqLaw::Ref => {
                        self.emit(
                            Op::RefEq {
                                eq: op == Eq,
                                dst,
                                a: lhs_reg,
                                b: rhs_reg,
                            },
                            sp,
                        );
                    }
                    EqLaw::Opt => {
                        if rhs_is_nil {
                            self.emit(
                                Op::RefEq {
                                    eq: op == Eq,
                                    dst,
                                    a: lhs_reg,
                                    b: rhs_reg,
                                },
                                sp,
                            );
                        } else {
                            self.lower_opt_cmp(op == Eq, dst, ty, lhs_reg, rhs_reg, sp)?;
                        }
                    }
                }
                Ok(TY_BOOL)
            }
            Lt | Gt | Le | Ge => {
                let Some(prim) = (if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                }) else {
                    return Err(());
                };
                let cmp = match op {
                    Lt => CmpOp::Lt,
                    Gt => CmpOp::Gt,
                    Le => CmpOp::Le,
                    _ => CmpOp::Ge,
                };
                let dst = self.new_reg(TY_BOOL);
                self.emit(cmpop(cmp, prim, dst, lhs_reg, rhs_reg), sp);
                Ok(TY_BOOL)
            }
            Add | Sub | Mul | Div | Mod => {
                let Some(prim) = (if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                })
                .filter(|p| p.is_int() || p.is_float()) else {
                    return Err(());
                };
                let aop = match op {
                    Add => ArithOp::Add,
                    Sub => ArithOp::Sub,
                    Mul => ArithOp::Mul,
                    Div => ArithOp::Div,
                    _ => ArithOp::Mod,
                };
                let dst = self.new_reg(ty);
                self.emit(arith(aop, prim, dst, lhs_reg, rhs_reg), sp);
                Ok(ty)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let Some(prim) = (if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                })
                .filter(|p| p.is_int()) else {
                    return Err(());
                };
                let bop = match op {
                    BitAnd => BitOp::And,
                    BitOr => BitOp::Or,
                    BitXor => BitOp::Xor,
                    Shl => BitOp::Shl,
                    _ => BitOp::Shr,
                };
                let dst = self.new_reg(ty);
                self.emit(bitop(bop, prim, dst, lhs_reg, rhs_reg), sp);
                Ok(ty)
            }
            And | Or => unreachable!(),
        }
    }

    pub(crate) fn lower_cast(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        operand: IrNode,
        from_key: &TypeKey,
        to: &TypeKey,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let from = self.lower_expr(ir, operand)?;
        debug_assert_eq!(self.ty(from_key)?, from);
        let src = self.code.last_reg();
        let want = self.ty(to)?;
        if self.compile.types.is_err(want) || self.compile.types.is_err(from) {
            return Err(());
        }
        let to_prim = match self.compile.types.table().kind(want) {
            TyKind::Prim(p) if numeric_prim(*p) => *p,
            _ => return Err(()),
        };
        let from_prim = match self.compile.types.table().kind(from).clone() {
            TyKind::Prim(p) => p,
            _ => return Err(()),
        };
        let dst = self.new_reg(want);
        self.emit(
            Op::Conv {
                dst,
                src,
                from: from_prim,
                to: to_prim,
            },
            sp,
        );
        Ok(want)
    }

    pub(crate) fn emit_slice_len(
        &mut self,
        recv: u16,
        info: &SliceInfo,
        sp: ModuleFileSpan,
    ) -> TcResult<u16> {
        let nat = match info.source {
            SliceKindIr::Array | SliceKindIr::Bytes => Nat::ArrLen,
            SliceKindIr::Str => Nat::StrLen,
        };
        let dst = self.new_reg(TY_I32);
        let (argv_off, argc) = self.pool_args(&[]);
        self.emit(
            Op::CallNat {
                nat,
                recv,
                argv_off,
                argc,
                dst,
            },
            sp,
        );
        Ok(dst)
    }

    pub(crate) fn emit_slice_get(
        &mut self,
        recv: u16,
        idx: u16,
        info: &SliceInfo,
        sp: ModuleFileSpan,
    ) -> TcResult<u16> {
        match info.source {
            SliceKindIr::Array => {
                let repr = self.compile.types.table().elem_of(info.elem);
                let dst = self.new_reg(info.elem);
                self.emit(
                    Op::ArrGet {
                        dst,
                        arr: recv,
                        idx,
                        repr,
                    },
                    sp,
                );
                Ok(dst)
            }
            SliceKindIr::Str => {
                let cp = self.new_reg(TY_U32);
                self.emit(
                    Op::StrCodeAt {
                        dst: cp,
                        s: recv,
                        idx,
                    },
                    sp,
                );
                let dst = self.new_reg(TY_STR);
                let (argv_off, argc) = self.pool_args(&[cp]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::StrFromCode,
                        recv: NOREG,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
                Ok(dst)
            }
            SliceKindIr::Bytes => {
                let repr = self.compile.types.table().elem_of(TY_U8);
                let dst = self.new_reg(TY_U8);
                self.emit(
                    Op::ArrGet {
                        dst,
                        arr: recv,
                        idx,
                        repr,
                    },
                    sp,
                );
                Ok(dst)
            }
        }
    }

    pub(crate) fn emit_slice_set(
        &mut self,
        recv: u16,
        idx: u16,
        val: u16,
        info: &SliceInfo,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        match info.source {
            SliceKindIr::Array => {
                let repr = self.compile.types.table().elem_of(info.elem);
                self.emit(
                    Op::ArrSet {
                        arr: recv,
                        idx,
                        val,
                        repr,
                    },
                    sp,
                );
                Ok(())
            }
            SliceKindIr::Str | SliceKindIr::Bytes => Err(()),
        }
    }
}

pub(crate) struct SliceInfo {
    pub(crate) source: SliceKindIr,
    pub(crate) elem: TypeId,
}
