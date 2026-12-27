//! Closures, async blocks, their capture parameters and the capture cell
//! rows (D13).

use super::*;
use crate::keyed::BindingId;
use crate::pkg::lower::frame::{self, CellLaw};
use crate::typed::{ChildIr, Kind, LocalRef};

impl<'a, 'b> Lowerer<'a, 'b> {
    /// Mint a body-local capture cell row for `binding` (keyed by the
    /// body and the binding) — the one cell-allocation home.
    pub(crate) fn mint_cell_row(
        &mut self,
        binding: BindingId,
        name: rut_ir::Name,
        ty: TypeId,
    ) -> TypeId {
        let key = TypeKey::CaptureCell {
            body: self.body_key.clone(),
            binding,
        };
        let cname = rut_ir::Name::new(
            rut_ir::sym::CELL,
            format!("#cell@{}@{}", name.text, binding.0),
        );
        let kind = TyKind::Struct {
            fields: vec![FieldInfo {
                name,
                ty,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        };
        self.compile.types.intern_row(kind, key, cname)
    }

    /// The binding's cell row iff its body's cell law promotes it.
    pub(crate) fn cell_for(
        &mut self,
        binding: BindingId,
        name: rut_ir::Name,
        ty: TypeId,
    ) -> Option<TypeId> {
        if !self.frames.cell_backed(binding) {
            return None;
        }
        Some(self.mint_cell_row(binding, name, ty))
    }

    #[allow(clippy::type_complexity)] // parent argv regs + child capture places
    pub(crate) fn parent_capture_plan(
        &mut self,
        sp: ModuleFileSpan,
        captures: &[LocalRef],
    ) -> TcResult<(Vec<u16>, Vec<(LocalRef, BindingPlace)>)> {
        let mut regs = Vec::with_capacity(captures.len());
        let mut specs = Vec::with_capacity(captures.len());
        for cap in captures {
            let parent_ref = LocalRef {
                up: cap.up.checked_sub(1).ok_or(())?,
                binding: cap.binding,
            };
            let pp = *self.frames.place(parent_ref);
            let reg = if pp.cell().is_some() {
                pp.reg()
            } else {
                self.read_local(pp, sp)?
            };
            regs.push(reg);
            specs.push((*cap, pp));
        }
        Ok((regs, specs))
    }

    fn lambda_key(&self, child: &ChildIr) -> crate::keyed::BodyKey {
        crate::keyed::BodyKey::Node {
            node: child.node.clone(),
            type_args: self.current_type_args(),
        }
    }

    pub(crate) fn lower_lambda(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        child: &ChildIr,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let fty = self.ty(&ir.node(node).ty)?;
        let captures = frame::captures(&child.ir);
        let (cap_regs, cap_specs) = self.parent_capture_plan(sp, &captures)?;
        let key = self.lambda_key(child);
        let fid = self.compile.build.body_slot(key.clone()).0;
        let dst = self.new_reg(fty);
        let (argv_off, argc) = self.pool_args(&cap_regs);
        self.emit(
            Op::MakeClosure {
                dst,
                func: fid,
                argv_off,
                argc,
            },
            sp,
        );
        self.compile
            .lower_child_body(&mut *self.frames, key, &child.ir, cap_specs)?;
        Ok(fty)
    }
}

/// The async block's child run through the same child-body lowering.
impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn async_block_key(&self, child: &ChildIr) -> crate::keyed::BodyKey {
        crate::keyed::BodyKey::Node {
            node: child.node.clone(),
            type_args: self.current_type_args(),
        }
    }
}

impl Compile<'_> {
    pub(crate) fn lower_child_body(
        &mut self,
        frames: &mut Frames,
        body_key: crate::keyed::BodyKey,
        ir: &TypedIr,
        cap_specs: Vec<(LocalRef, BindingPlace)>,
    ) -> TcResult<()> {
        let node = match &body_key {
            BodyKey::Node { node, .. } => node.clone(),
            BodyKey::EngineNative(_) => return Err(()),
        };
        let sp = ir.span(ir.body);
        let at = sp.range(0, 0);
        let n_caps = cap_specs.len() as u32;
        self.in_owner(
            node.pkg.clone(),
            node.module,
            Some(body_key.clone()),
            |this| {
                let mut child =
                    Lowerer::new(this, super::positions_of(ir), frames, body_key.clone(), at);
                let mut param_tys = Vec::new();
                let mut param_places = Vec::new();
                let mut param_entries = Vec::new();
                for pb in &ir.params {
                    let ty = child.ty(&pb.ty)?;
                    let reg = child.new_reg(ty);
                    param_places.push((pb.binding, BindingPlace::Reg { reg, ty }));
                    param_entries.push((pb.binding, ty, reg));
                    param_tys.push(ty);
                }
                let mut capture_places = Vec::with_capacity(cap_specs.len());
                for (lr, parent_place) in cap_specs {
                    let cap_ty = parent_place.cell().unwrap_or_else(|| parent_place.ty());
                    let reg = child.new_reg(cap_ty);
                    let place = match parent_place {
                        BindingPlace::Cell { cell, ty, .. } => BindingPlace::Cell { reg, cell, ty },
                        BindingPlace::Reg { ty, .. } => BindingPlace::Reg { reg, ty },
                    };
                    capture_places.push((lr, place));
                    param_tys.push(cap_ty);
                }
                let law: CellLaw = frame::law(ir, false);
                let mark = child
                    .frames
                    .push_child(body_key.clone(), capture_places, law);
                for (binding, place) in param_places {
                    child.frames.bind(binding, place);
                }
                for (b, ty, old) in param_entries {
                    let name = super::binding_name(ir, b);
                    if let Some(cty) = child.cell_for(b, name, ty) {
                        let crec = child.new_reg(cty);
                        let (argv_off, argc) = child.pool_args(&[old]);
                        child.emit(
                            Op::MakeRecord {
                                dst: crec,
                                ty: cty,
                                argv_off,
                                argc,
                            },
                            at,
                        );
                        child.frames.bind(
                            b,
                            BindingPlace::Cell {
                                reg: crec,
                                cell: cty,
                                ty,
                            },
                        );
                    }
                }
                let ret_ty = child.ty(&ir.ret)?;
                let name: Box<str> = match node.node.kind {
                    rut_ast::NodeKindId::AsyncBlock | rut_ast::NodeKindId::Block => {
                        format!("async@{}", node.node.idx).into()
                    }
                    _ => format!("lambda@{}", node.node.idx).into(),
                };
                let shape = FuncShape {
                    name,
                    params: param_tys,
                    ret: ret_ty,
                    n_captures: n_caps,
                };
                let is_block = matches!(ir.node(ir.body).kind, Kind::Block { value: true, .. });
                if is_block {
                    let tail_ty = child.lower_block_value(ir, ir.body)?;
                    if let Some(t) = tail_ty {
                        child.emit_body_tail(ir, ir.body, t)?;
                    }
                    child.emit(Op::Ret { val: None }, at);
                } else {
                    let _ = child.lower_expr(ir, ir.body)?;
                    let reg = child.code.last_reg();
                    child.emit(Op::Ret { val: Some(reg) }, at);
                }
                child.verify_bindings(ir)?;
                let code = child.build_into(shape)?;
                frames.pop(mark);
                this.build.define_body(body_key, code);
                Ok(())
            },
        )
    }
}
