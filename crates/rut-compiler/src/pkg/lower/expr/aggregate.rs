//! Tuple, array and record/map lowering (the aggregate literal forms).

use rut_ir::ops::*;
use rut_ir::program::ConstVal;

use super::super::*;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_tuple(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        elems: &[IrNode],
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let mut vals = Vec::new();
        for e in elems {
            let _ = self.lower_expr(ir, *e)?;
            vals.push(self.code.last_reg());
        }
        let ty = self.ty(&ir.node(node).ty)?;
        let dst = self.new_reg(ty);
        let (argv_off, argc) = self.pool_args(&vals);
        self.emit(
            Op::MakeRecord {
                dst,
                ty,
                argv_off,
                argc,
            },
            sp,
        );
        Ok(ty)
    }

    pub(crate) fn lower_array_lit(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        elems: &[IrNode],
        _elem: &TypeKey,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let mut regs = Vec::new();
        for e in elems {
            let _ = self.lower_expr(ir, *e)?;
            regs.push(self.code.last_reg());
        }
        let aty = self.ty(&ir.node(node).ty)?;
        let dst = self.new_reg(aty);
        let (argv_off, argc) = self.pool_args(&regs);
        self.emit(
            Op::ArrLit {
                dst,
                ty: aty,
                argv_off,
                argc,
            },
            sp,
        );
        Ok(aty)
    }

    pub(crate) fn lower_array_repeat(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        value: IrNode,
        count: IrNode,
        elem: &TypeKey,
        zero_fill: bool,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let _ = self.lower_expr(ir, value)?;
        let val = self.code.last_reg();
        let _ = self.lower_expr(ir, count)?;
        let len = self.code.last_reg();
        let elem_ty = self.ty(elem)?;
        let aty = self.ty(&ir.node(node).ty)?;
        let dst = self.new_reg(aty);
        self.emit(Op::ArrNew { dst, ty: aty, len }, sp);
        if zero_fill {
            self.code.set_last_reg(dst);
            return Ok(aty);
        }
        let zero = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: zero, bits: 0 }, sp);
        let idx = self.new_reg(TY_I32);
        self.emit(
            Op::Mov {
                dst: idx,
                src: zero,
            },
            sp,
        );
        let one = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: one, bits: 1 }, sp);
        let l_head = self.code.new_lab();
        let l_body = self.code.new_lab();
        let l_end = self.code.new_lab();
        self.code.bind_lab(l_head);
        self.emit(Op::LoopHead, sp);
        let more = self.new_reg(TY_BOOL);
        self.emit(cmpop(CmpOp::Lt, PrimTy::I32, more, idx, len), sp);
        self.br(more, l_body, l_end);
        self.code.bind_lab(l_body);
        let repr = self.types.table().elem_of(elem_ty);
        self.emit(
            Op::ArrSet {
                arr: dst,
                idx,
                val,
                repr,
            },
            sp,
        );
        let next = self.new_reg(TY_I32);
        self.emit(arith(ArithOp::Add, PrimTy::I32, next, idx, one), sp);
        self.emit(
            Op::Mov {
                dst: idx,
                src: next,
            },
            sp,
        );
        self.jmp(l_head);
        self.code.bind_lab(l_end);
        self.code.set_last_reg(dst);
        Ok(aty)
    }

    pub(crate) fn lower_fstr(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        parts: &[FStrPart],
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let mut regs = Vec::new();
        for p in parts {
            match p {
                FStrPart::Lit(s) => {
                    let k = self.konst(ConstVal::Str(s.to_string()));
                    let reg = self.new_reg(TY_STR);
                    self.emit(Op::Const { dst: reg, k }, sp);
                    regs.push(reg);
                }
                FStrPart::Hole(e) => {
                    let t = self.lower_expr(ir, *e)?;
                    if let TyKind::Opt { .. } = self.types.table().kind(t) {
                        return Err(());
                    }
                    let src = self.code.last_reg();
                    if t == TY_STR {
                        regs.push(src);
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
                        regs.push(sreg);
                    }
                }
            }
        }
        if regs.len() == 1 {
            self.code.set_last_reg(regs[0]);
            return Ok(TY_STR);
        }
        let dst = self.new_reg(TY_STR);
        let (argv_off, argc) = self.pool_args(&regs);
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
        Ok(TY_STR)
    }

    pub(crate) fn lower_record(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        sty: &TypeKey,
        fields: &[RecordFieldIr],
        entries: &[MapEntryIr],
        is_map: bool,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let sty = self.ty(sty)?;
        if is_map {
            let TyKind::Map { key: _, val } = *self.types.table().kind(sty) else {
                return Err(());
            };
            let cap = self.new_reg(TY_I32);
            self.emit(
                Op::ConstRaw {
                    dst: cap,
                    bits: entries.len() as u64,
                },
                sp,
            );
            let map_reg = self.new_reg(sty);
            self.emit(
                Op::MapNew {
                    dst: map_reg,
                    ty: sty,
                    cap,
                },
                sp,
            );
            for e in entries {
                let _ = self.lower_expr(ir, e.key)?;
                let kreg = self.code.last_reg();
                let _ = self.lower_expr(ir, e.val)?;
                let mut argv = vec![kreg];
                if val != TY_NIL {
                    let vreg = self.code.last_reg();
                    let opt = self.ty(&TypeKey::Opt(Box::new(self.key(val))))?;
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
                        recv: map_reg,
                        argv_off,
                        argc,
                        dst: NOREG,
                    },
                    sp,
                );
            }
            self.code.set_last_reg(map_reg);
            return Ok(sty);
        }
        let mut val_regs: Vec<Option<u16>> = vec![None; fields.len()];
        let mut explicit: Vec<(usize, IrNode)> = Vec::new();
        for (i, f) in fields.iter().enumerate() {
            if let Some(v) = f.value {
                explicit.push((i, v));
            }
        }
        explicit.sort_by_key(|(_, n)| n.0);
        for (i, v) in explicit {
            let _ = self.lower_expr(ir, v)?;
            val_regs[i] = Some(self.code.last_reg());
        }
        for (i, f) in fields.iter().enumerate() {
            if val_regs[i].is_some() {
                continue;
            }
            let init = f.init.as_deref().ok_or(())?;
            let key = crate::keyed::BodyKey::Node {
                node: init.field.clone(),
                type_args: init.type_args.clone(),
            };
            let fid = self.body_fid(&key, sp)?;
            let fty = self.ty(&f.ty)?;
            let dst = self.new_reg(fty);
            let (argv_off, argc) = self.pool_args(&[]);
            self.emit(
                Op::Call {
                    func: fid,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
            val_regs[i] = Some(dst);
        }
        let vals: Vec<u16> = val_regs.into_iter().map(|r| r.unwrap_or(NOREG)).collect();
        let dst = self.new_reg(sty);
        let (argv_off, argc) = self.pool_args(&vals);
        self.emit(
            Op::MakeRecord {
                dst,
                ty: sty,
                argv_off,
                argc,
            },
            sp,
        );
        Ok(sty)
    }
}
