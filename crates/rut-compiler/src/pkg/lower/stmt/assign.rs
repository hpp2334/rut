//! Assignment lowering: target places and compound operators.

use super::super::expr::SliceInfo;
use super::super::*;
use rut_ir::ops::*;
use rut_ir::program::ConstVal;

impl<'a, 'b> Lowerer<'a, 'b> {
    fn emit_compound(
        &mut self,
        bin: BinKind,
        ty: TypeId,
        a: u16,
        b: u16,
        dst: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        use BinKind::*;
        let prim = match self.compile.types.table().kind(ty) {
            TyKind::Prim(p) => Some(*p),
            _ => None,
        };
        match bin {
            Add | Sub | Mul | Div | Mod => {
                let Some(prim) = prim.filter(|p| p.is_int() || p.is_float()) else {
                    return Err(());
                };
                let aop = match bin {
                    Add => ArithOp::Add,
                    Sub => ArithOp::Sub,
                    Mul => ArithOp::Mul,
                    Div => ArithOp::Div,
                    _ => ArithOp::Mod,
                };
                self.emit(arith(aop, prim, dst, a, b), sp);
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let Some(prim) = prim.filter(|p| p.is_int()) else {
                    return Err(());
                };
                let bop = match bin {
                    BitAnd => BitOp::And,
                    BitOr => BitOp::Or,
                    BitXor => BitOp::Xor,
                    Shl => BitOp::Shl,
                    _ => BitOp::Shr,
                };
                self.emit(bitop(bop, prim, dst, a, b), sp);
            }
            And | Or | Eq | Ne | Lt | Gt | Le | Ge => return Err(()),
        }
        Ok(())
    }

    pub(crate) fn lower_assign(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        op: Option<BinKind>,
        target: &AssignTarget,
        value: Option<IrNode>,
    ) -> TcResult<()> {
        let sp = ir.span(node);
        match target {
            AssignTarget::Local {
                local,
                ty,
                accumulate_fstr,
            } => {
                let place = self.place(*local)?;
                let ty_id = self.ty(ty)?;
                if *accumulate_fstr {
                    let cell = place.cell().is_some();
                    let acc = if cell {
                        self.read_local(place, sp)?
                    } else {
                        place.reg()
                    };
                    let mut part_regs = vec![acc];
                    if let Some(parts) = ir.node(node).kind.clone().assign_acc_parts() {
                        for p in parts {
                            match p {
                                FStrPart::Lit(s) => {
                                    let k = self.konst(ConstVal::Str(s.to_string()));
                                    let reg = self.new_reg(TY_STR);
                                    self.emit(Op::Const { dst: reg, k }, sp);
                                    part_regs.push(reg);
                                }
                                FStrPart::Hole(e) => {
                                    let t = self.lower_expr(ir, e)?;
                                    let src = self.code.last_reg();
                                    if t == TY_STR {
                                        part_regs.push(src);
                                    } else {
                                        let sreg = self.new_reg(TY_STR);
                                        let (argv_off, argc) = self.pool_args(&[src]);
                                        self.emit(
                                            Op::CallNat {
                                                nat: Nat::Str,
                                                recv: NOREG,
                                                argv_off,
                                                argc,
                                                dst: sreg,
                                            },
                                            sp,
                                        );
                                        part_regs.push(sreg);
                                    }
                                }
                            }
                        }
                    }
                    let dst = if cell { self.new_reg(TY_STR) } else { acc };
                    let (argv_off, argc) = self.pool_args(&part_regs);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::Concat,
                            recv: NOREG,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                    if cell {
                        self.write_local(place, dst, sp);
                    }
                    return Ok(());
                }
                match op {
                    None => {
                        let v = value.ok_or(())?;
                        let _ = self.lower_expr(ir, v)?;
                        let src = self.code.last_reg();
                        self.write_local(place, src, sp);
                    }
                    Some(bin) => {
                        let cur = self.read_local(place, sp)?;
                        let v = value.ok_or(())?;
                        let _ = self.lower_expr(ir, v)?;
                        let val_reg = self.code.last_reg();
                        let res = self.new_reg(ty_id);
                        self.emit_compound(bin, ty_id, cur, val_reg, res, sp)?;
                        self.write_local(place, res, sp);
                    }
                }
                Ok(())
            }
            AssignTarget::Chain { head, hops, last } => {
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
                let _ = cur_ty;
                let fty = self.ty(&last.ty)?;
                self.store_field(ir, cur, last.index, fty, op, value, sp)
            }
            AssignTarget::Field { recv, index, ty } => {
                let _ = self.lower_expr(ir, *recv)?;
                let rreg = self.code.last_reg();
                let fty = self.ty(ty)?;
                self.store_field(ir, rreg, *index, fty, op, value, sp)
            }
            AssignTarget::IndexMap {
                recv,
                idx,
                key,
                val,
            } => {
                let _ = self.lower_expr(ir, *recv)?;
                let rreg = self.code.last_reg();
                let key_ty = self.ty(key)?;
                let _ = self.lower_expr(ir, *idx)?;
                let kreg = self.code.last_reg();
                let val_ty = self.ty(val)?;
                match op {
                    None => {
                        let v = value.ok_or(())?;
                        let _ = self.lower_expr(ir, v)?;
                        let mut argv = vec![kreg];
                        if val_ty != TY_NIL {
                            let vreg = self.code.last_reg();
                            let opt = self.ty(&TypeKey::Opt(Box::new(self.key(val_ty))))?;
                            let box_reg = self.new_reg(opt);
                            self.emit(
                                Op::MakeOpt {
                                    dst: box_reg,
                                    src: vreg,
                                    ty: opt,
                                },
                                sp,
                            );
                            argv.push(box_reg);
                        }
                        let (argv_off, argc) = self.pool_args(&argv);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::TablePut,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst: NOREG,
                            },
                            sp,
                        );
                    }
                    Some(bin) => {
                        let opt = self.ty(&TypeKey::Opt(Box::new(self.key(val_ty))))?;
                        let box_reg = self.new_reg(opt);
                        let (argv_off, argc) = self.pool_args(&[kreg]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::TableGet,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst: box_reg,
                            },
                            sp,
                        );
                        let (payload_ty, payload) = self.deref_one(opt, box_reg, sp)?;
                        let v = value.ok_or(())?;
                        let _ = self.lower_expr(ir, v)?;
                        let val_reg = self.code.last_reg();
                        let res = self.new_reg(payload_ty);
                        self.emit_compound(bin, payload_ty, payload, val_reg, res, sp)?;
                        let boxed = self.new_reg(opt);
                        self.emit(
                            Op::MakeOpt {
                                dst: boxed,
                                src: res,
                                ty: opt,
                            },
                            sp,
                        );
                        let (argv_off, argc) = self.pool_args(&[kreg, boxed]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::TablePut,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst: NOREG,
                            },
                            sp,
                        );
                    }
                }
                let _ = key_ty;
                Ok(())
            }
            AssignTarget::IndexSeq {
                recv,
                idx,
                elem,
                source,
            } => {
                let _ = self.lower_expr(ir, *recv)?;
                let rreg = self.code.last_reg();
                let _ = self.lower_expr(ir, *idx)?;
                let ireg = self.code.last_reg();
                let elem_ty = self.ty(elem)?;
                let info = SliceInfo {
                    source: *source,
                    elem: elem_ty,
                };
                match op {
                    None => {
                        let v = value.ok_or(())?;
                        let _ = self.lower_expr(ir, v)?;
                        let vreg = self.code.last_reg();
                        self.emit_slice_set(rreg, ireg, vreg, &info, sp)?;
                    }
                    Some(bin) => {
                        let cur = self.emit_slice_get(rreg, ireg, &info, sp)?;
                        let v = value.ok_or(())?;
                        let _ = self.lower_expr(ir, v)?;
                        let val_reg = self.code.last_reg();
                        let res = self.new_reg(elem_ty);
                        self.emit_compound(bin, elem_ty, cur, val_reg, res, sp)?;
                        let res = self.coerce_to(elem_ty, elem_ty, res, sp);
                        self.emit_slice_set(rreg, ireg, res, &info, sp)?;
                    }
                }
                Ok(())
            }
            AssignTarget::Defer => Err(()),
        }
    }

    #[allow(clippy::too_many_arguments)] // long lowering signature
    fn store_field(
        &mut self,
        ir: &TypedIr,
        obj: u16,
        fidx: u32,
        fty: TypeId,
        op: Option<BinKind>,
        value: Option<IrNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        match op {
            None => {
                let v = value.ok_or(())?;
                let _ = self.lower_expr(ir, v)?;
                self.emit(
                    Op::SetF {
                        obj,
                        field: fidx,
                        val: self.code.last_reg(),
                        repr: self.compile.types.table().repr_of(fty),
                    },
                    sp,
                );
            }
            Some(bin) => {
                let cur_v = self.new_reg(fty);
                self.emit(
                    Op::GetF {
                        dst: cur_v,
                        obj,
                        field: fidx,
                        repr: self.compile.types.table().repr_of(fty),
                    },
                    sp,
                );
                let v = value.ok_or(())?;
                let _ = self.lower_expr(ir, v)?;
                let val_reg = self.code.last_reg();
                let res = self.new_reg(fty);
                self.emit_compound(bin, fty, cur_v, val_reg, res, sp)?;
                let res = self.coerce_to(fty, fty, res, sp);
                self.emit(
                    Op::SetF {
                        obj,
                        field: fidx,
                        val: res,
                        repr: self.compile.types.table().repr_of(fty),
                    },
                    sp,
                );
            }
        }
        Ok(())
    }
}

trait AssignAccParts {
    fn assign_acc_parts(self) -> Option<Vec<FStrPart>>;
}

impl AssignAccParts for Kind {
    fn assign_acc_parts(self) -> Option<Vec<FStrPart>> {
        match self {
            Kind::Assign { acc_parts, .. } => acc_parts,
            _ => None,
        }
    }
}
