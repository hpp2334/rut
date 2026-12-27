//! Loop lowering: while, C-style and sequence loops.

use super::super::expr::SliceInfo;
use super::super::*;
use crate::pkg::state::TypeComposing;
use rut_ir::ops::*;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_while(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        cond: IrNode,
        body: IrNode,
        never_falls: bool,
    ) -> TcResult<()> {
        let sp = ir.span(node);
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let l_head = self.code.new_lab();
        let l_body = self.code.new_lab();
        let l_end = self.code.new_lab();
        self.code.bind_lab(l_head);
        self.emit(Op::LoopHead, sp);
        let _ = self.lower_expr(ir, cond)?;
        let cond_reg = self.code.last_reg();
        self.br(cond_reg, l_body, l_end);
        self.code.bind_lab(l_body);
        self.flow.push_loop(l_head, l_end);
        self.lower_block(ir, body)?;
        self.flow.pop_loop();
        self.jmp(l_head);
        self.code.bind_lab(l_end);
        self.flow.set_terminated(saved || never_falls);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // long lowering signature
    pub(crate) fn lower_for_c(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        init: IrNode,
        cond: IrNode,
        update: IrNode,
        body: IrNode,
        binding: &(crate::keyed::BindingId, TypeKey),
    ) -> TcResult<()> {
        let sp = ir.span(node);
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let _ = self
            .lower_expr(ir, init)
            .unwrap_or_else(|_| panic!("forc init"));
        let reg = self.code.last_reg();
        let bty = self
            .ty(&binding.1)
            .unwrap_or_else(|_| panic!("forc binding ty"));
        let name = binding_name(ir, binding.0);
        self.bind_local(binding.0, name, bty, reg, sp);
        let l_head = self.code.new_lab();
        let l_body = self.code.new_lab();
        let l_end = self.code.new_lab();
        self.code.bind_lab(l_head);
        self.emit(Op::LoopHead, sp);
        let _ = self
            .lower_expr(ir, cond)
            .unwrap_or_else(|_| panic!("forc cond"));
        let cond_reg = self.code.last_reg();
        self.br(cond_reg, l_body, l_end);
        self.code.bind_lab(l_body);
        let l_cont = self.code.new_lab();
        self.flow.push_loop(l_cont, l_end);
        self.lower_block(ir, body)
            .unwrap_or_else(|_| panic!("forc body"));
        self.flow.pop_loop();
        self.code.bind_lab(l_cont);
        let _ = self
            .lower_expr(ir, update)
            .unwrap_or_else(|_| panic!("forc update"));
        self.jmp(l_head);
        self.code.bind_lab(l_end);
        self.flow.set_terminated(saved);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // long lowering signature
    pub(crate) fn lower_for_of(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        iter: IrNode,
        body: IrNode,
        loop_bindings: &[(crate::keyed::BindingId, TypeKey)],
        destructure: bool,
        map: bool,
    ) -> TcResult<()> {
        let sp = ir.span(node);
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let mut it = self.lower_expr(ir, iter)?;
        let mut iter_reg = self.code.last_reg();
        if map {
            let TyKind::Map { key, val } = *self.compile.types.table().kind(it) else {
                return Err(());
            };
            let elem = TypeComposing::tuple(vec![key, val])
                .intern(&mut self.compile.types, &mut self.compile.names);
            let entries_ty =
                TypeComposing::array(elem).intern(&mut self.compile.types, &mut self.compile.names);
            let entries = self.new_reg(entries_ty);
            self.emit(
                Op::MapEntries {
                    dst: entries,
                    map: iter_reg,
                    ty: elem,
                },
                sp,
            );
            it = entries_ty;
            iter_reg = entries;
        }
        let info = match *self.compile.types.table().kind(it) {
            TyKind::Array { elem } => SliceInfo {
                source: SliceKindIr::Array,
                elem,
            },
            TyKind::Str => SliceInfo {
                source: SliceKindIr::Str,
                elem: TY_STR,
            },
            TyKind::Bytes => SliceInfo {
                source: SliceKindIr::Bytes,
                elem: TY_U8,
            },
            _ => return Err(()),
        };
        let elem_ty = info.elem;
        let idx = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: idx, bits: 0 }, sp);
        let mut var_cell: Option<TypeId> = None;
        let mut cell_reg = NOREG;
        if !destructure {
            if let Some((binding, _)) = loop_bindings.first() {
                if self.frames.cell_backed(*binding) {
                    let cname = binding_name(ir, *binding);
                    let cty = self.mint_cell_row(*binding, cname, elem_ty);
                    let crec = self.new_reg(cty);
                    let null = self.new_reg(elem_ty);
                    self.emit(Op::ConstRaw { dst: null, bits: 0 }, sp);
                    let (argv_off, argc) = self.pool_args(&[null]);
                    self.emit(
                        Op::MakeRecord {
                            dst: crec,
                            ty: cty,
                            argv_off,
                            argc,
                        },
                        sp,
                    );
                    self.frames.bind(
                        *binding,
                        BindingPlace::Cell {
                            reg: crec,
                            cell: cty,
                            ty: elem_ty,
                        },
                    );
                    var_cell = Some(cty);
                    cell_reg = crec;
                }
            }
        }
        let hoisted_len = Some(self.emit_slice_len(iter_reg, &info, sp)?);
        let l_head = self.code.new_lab();
        let l_body = self.code.new_lab();
        let l_end = self.code.new_lab();
        let l_cont = self.code.new_lab();
        self.code.bind_lab(l_head);
        self.emit(Op::LoopHead, sp);
        let len_reg = match hoisted_len {
            Some(r) => r,
            None => self.emit_slice_len(iter_reg, &info, sp)?,
        };
        let cond_reg = self.new_reg(TY_BOOL);
        self.emit(cmpop(CmpOp::Lt, PrimTy::I32, cond_reg, idx, len_reg), sp);
        self.br(cond_reg, l_body, l_end);
        self.code.bind_lab(l_body);
        let var_reg = self.emit_slice_get(iter_reg, idx, &info, sp)?;
        if destructure {
            let TyKind::Struct { fields } = self.compile.types.table().kind(elem_ty).clone() else {
                return Err(());
            };
            for (i, (b, bty)) in loop_bindings.iter().enumerate() {
                let fty = fields.get(i).map(|f| f.ty).unwrap_or_else(|| TY_NIL);
                let reg = self.new_reg(fty);
                self.emit(
                    Op::GetF {
                        dst: reg,
                        obj: var_reg,
                        field: i as u32,
                        repr: self.compile.types.table().repr_of(fty),
                    },
                    sp,
                );
                let bty_id = self.ty(bty)?;
                let name = binding_name(ir, *b);
                self.bind_local(*b, name, bty_id, reg, sp);
            }
        } else {
            if let Some(_cty) = var_cell {
                let repr = self.compile.types.table().repr_of(elem_ty);
                self.emit(
                    Op::SetF {
                        obj: cell_reg,
                        field: 0,
                        val: var_reg,
                        repr,
                    },
                    sp,
                );
            } else if let Some((b, _)) = loop_bindings.first() {
                self.frames.bind(
                    *b,
                    BindingPlace::Reg {
                        reg: var_reg,
                        ty: elem_ty,
                    },
                );
            }
        }
        self.flow.push_loop(l_cont, l_end);
        self.lower_block(ir, body)?;
        self.flow.pop_loop();
        self.code.bind_lab(l_cont);
        let one = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: one, bits: 1 }, sp);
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
        self.flow.set_terminated(saved);
        Ok(())
    }
}
