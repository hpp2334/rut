//! Statement lowering: the statement core, with `assign` and `loops` submodules.

use rut_ir::ops::*;

use super::*;

mod assign;
mod loops;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn lower_block_expr(&mut self, ir: &TypedIr, node: IrNode) -> TcResult<TypeId> {
        let k = ir.node(node).kind.clone();
        match k {
            Kind::Block { value, .. } => {
                if value {
                    let v = self.lower_block_value(ir, node)?;
                    Ok(v.unwrap_or(TY_NIL))
                } else {
                    self.lower_block(ir, node)?;
                    Ok(TY_NIL)
                }
            }
            _ => Err(()),
        }
    }

    pub(crate) fn lower_block_value(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
    ) -> TcResult<Option<TypeId>> {
        let Kind::Block {
            value: _,
            stmts,
            tail,
            tail_if,
        } = ir.node(node).kind.clone()
        else {
            return Err(());
        };
        self.flow.set_span(ir.span(node));
        for s in &stmts {
            {
                let k = ir.node(*s).kind.clone();
                self.lower_stmt(ir, *s, &k)?;
            }
        }
        let produced = if let Some(e) = tail {
            let t = self.lower_expr(ir, e)?;
            Some((Some(t), self.code.last_reg()))
        } else if let Some(ifn) = tail_if {
            let t = self.lower_if_value(ir, ifn)?;
            Some((t, self.code.last_reg()))
        } else {
            None
        };
        match produced {
            None | Some((None, _)) => Ok(None),
            Some((Some(TY_NIL), _)) => Ok(Some(TY_NIL)),
            Some((Some(t), src)) => {
                let out = self.new_reg(t);
                let sp = self.flow.span();
                self.mov_slot(out, src, t, sp);
                Ok(Some(t))
            }
        }
    }

    pub(crate) fn lower_block(&mut self, ir: &TypedIr, node: IrNode) -> TcResult<()> {
        let Kind::Block {
            value: _,
            stmts,
            tail,
            ..
        } = ir.node(node).kind.clone()
        else {
            return Err(());
        };
        for s in &stmts {
            {
                let k = ir.node(*s).kind.clone();
                self.lower_stmt(ir, *s, &k)?;
            }
        }
        if let Some(e) = tail {
            let _ = self.lower_expr(ir, e)?;
        }
        Ok(())
    }

    pub(crate) fn lower_stmt(&mut self, ir: &TypedIr, node: IrNode, kind: &Kind) -> TcResult<()> {
        let sp = ir.span(node);
        self.flow.set_span(sp);
        match kind {
            Kind::Let {
                init,
                ty,
                bindings,
                destructure,
            } => self.lower_let(ir, node, *init, ty, bindings, *destructure),
            Kind::IfStmt {
                cond,
                rest,
                has_else,
                value_mode,
            } => {
                if *value_mode {
                    let _ = self.lower_if_value(ir, node)?;
                } else {
                    self.lower_if_stmt(ir, node, *cond, rest, *has_else)?;
                }
                Ok(())
            }
            Kind::While {
                cond,
                body,
                never_falls,
            } => self.lower_while(ir, node, *cond, *body, *never_falls),
            Kind::ForOf {
                iter,
                body,
                loop_bindings,
                destructure,
                map,
            } => self.lower_for_of(ir, node, *iter, *body, loop_bindings, *destructure, *map),
            Kind::ForC {
                init,
                cond,
                update,
                body,
                binding,
            } => self.lower_for_c(ir, node, *init, *cond, *update, *body, binding),
            Kind::Return { value } => {
                self.flow.set_terminated(true);
                match value {
                    Some(v) => {
                        let _ = self.lower_expr(ir, *v)?;
                        let reg = self.code.last_reg();
                        self.emit(Op::Ret { val: Some(reg) }, sp);
                    }
                    None => {
                        self.emit(Op::Ret { val: None }, sp);
                    }
                }
                Ok(())
            }
            Kind::When {
                scrut,
                result_ty,
                arms,
            } => {
                let saved = self.flow.terminated();
                self.flow.set_terminated(false);
                let _ = self.lower_when(ir, node, *scrut, result_ty.as_ref(), arms, true)?;
                self.flow.or_terminated(saved);
                Ok(())
            }
            Kind::Break => {
                let Some((_, brk)) = self.flow.loop_labels() else {
                    return Err(());
                };
                self.jmp(brk);
                self.flow.set_terminated(true);
                Ok(())
            }
            Kind::Continue => {
                let Some((cont, _)) = self.flow.loop_labels() else {
                    return Err(());
                };
                self.jmp(cont);
                self.flow.set_terminated(true);
                Ok(())
            }
            Kind::ExprStmt { expr } => {
                let _ = self.lower_expr(ir, *expr)?;
                Ok(())
            }
            Kind::ErrorStmt => Err(()),
            Kind::Block { .. } => self.lower_block_expr(ir, node).map(|_| ()),
            _ => Err(()),
        }
    }

    fn lower_let(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        init: IrNode,
        ty: &TypeKey,
        bindings: &[(crate::keyed::BindingId, TypeKey)],
        destructure: bool,
    ) -> TcResult<()> {
        let sp = ir.span(node);
        let _ = self.lower_expr(ir, init)?;
        if !destructure {
            let src = self.code.last_reg();
            if let Some((b, bty)) = bindings.first() {
                let bty_id = self.ty(bty)?;
                let name = binding_name(ir, *b);
                self.bind_local(*b, name, bty_id, src, sp);
            } else {
                let ty_id = self.ty(ty)?;
                let _ = ty_id;
            }
        } else {
            let tuple_reg = self.code.last_reg();
            let tuple_ty = self.ty(ty)?;
            let fields = match self.types.table().kind(tuple_ty).clone() {
                TyKind::Struct { fields } => fields,
                _ => return Err(()),
            };
            for (i, (b, bty)) in bindings.iter().enumerate() {
                let fty = fields.get(i).map(|f| f.ty).unwrap_or_else(|| TY_NIL);
                let bty_id = self.ty(bty)?;
                let _ = fty;
                let reg = self.new_reg(bty_id);
                self.emit(
                    Op::GetF {
                        dst: reg,
                        obj: tuple_reg,
                        field: i as u32,
                        repr: self.types.table().repr_of(bty_id),
                    },
                    sp,
                );
                let name = binding_name(ir, *b);
                self.bind_local(*b, name, bty_id, reg, sp);
            }
        }
        Ok(())
    }

    fn lower_if_stmt(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        cond: IrNode,
        rest: &[IrNode],
        has_else: bool,
    ) -> TcResult<Option<TypeId>> {
        let sp = ir.span(node);
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let _ = self.lower_expr(ir, cond)?;
        let cond_reg = self.code.last_reg();
        if let Some(bits) = self.folded_cond(cond_reg) {
            let mut term = false;
            if bits != 0 {
                if let Some(then) = rest.first() {
                    self.lower_block(ir, *then)?;
                    term = self.flow.terminated();
                }
            } else if has_else {
                if let Some(els) = rest.first() {
                    match ir.node(*els).kind {
                        Kind::IfStmt { .. } => {
                            self.lower_stmt(ir, *els, &ir.node(*els).kind.clone())?;
                        }
                        _ => self.lower_block(ir, *els)?,
                    }
                    term = self.flow.terminated();
                }
            }
            self.flow.set_terminated(saved || term);
            return Ok(None);
        }
        let l_then = self.code.new_lab();
        let l_end = self.code.new_lab();
        let else_label = if has_else { self.code.new_lab() } else { l_end };
        self.br(cond_reg, l_then, else_label);
        self.code.bind_lab(l_then);
        let then_node = rest.first().copied().ok_or(())?;
        self.lower_block(ir, then_node)?;
        let then_term = self.flow.terminated();
        self.flow.set_terminated(false);
        self.jmp(l_end);
        let mut else_term = false;
        if has_else {
            self.code.bind_lab(else_label);
            if let Some(els) = rest.get(1).copied() {
                match ir.node(els).kind {
                    Kind::IfStmt { .. } => {
                        self.lower_stmt(ir, els, &ir.node(els).kind.clone())?;
                    }
                    _ => self.lower_block(ir, els)?,
                }
                else_term = self.flow.terminated();
            }
        }
        self.flow.set_terminated(saved || (then_term && else_term));
        self.code.bind_lab(l_end);
        let _ = sp;
        Ok(None)
    }

    pub(crate) fn lower_if_value(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
    ) -> TcResult<Option<TypeId>> {
        let Kind::IfStmt {
            cond,
            rest,
            has_else,
            value_mode: _,
        } = ir.node(node).kind.clone()
        else {
            return Err(());
        };
        let sp = ir.span(node);
        if !has_else {
            if matches!(ir.node(cond).kind, Kind::IfStmt { .. }) {
                self.lower_stmt(ir, cond, &ir.node(cond).kind.clone())?;
            } else {
                let _ = self.lower_expr(ir, cond)?;
            }
            return Ok(None);
        }
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let _ = self.lower_expr(ir, cond)?;
        let cond_reg = self.code.last_reg();
        if let Some(bits) = self.folded_cond(cond_reg) {
            let (value, term) = if bits != 0 {
                let t = rest
                    .first()
                    .map(|n| self.lower_block_value(ir, *n))
                    .transpose()?
                    .flatten();
                (t, self.flow.terminated())
            } else {
                match rest.first().copied() {
                    Some(els) => match ir.node(els).kind {
                        Kind::IfStmt { .. } => {
                            let t = self.lower_if_value(ir, els)?;
                            (t, self.flow.terminated())
                        }
                        _ => {
                            let t = self.lower_block_value(ir, els)?;
                            (t, self.flow.terminated())
                        }
                    },
                    None => (None, self.flow.terminated()),
                }
            };
            self.flow.set_terminated(saved || term);
            return Ok(value);
        }
        let l_then = self.code.new_lab();
        let l_else = self.code.new_lab();
        let l_end = self.code.new_lab();
        self.br(cond_reg, l_then, l_else);
        self.code.bind_lab(l_then);
        self.flow.set_terminated(false);
        let then_node = rest.first().copied().ok_or(())?;
        let t1 = self.lower_block_value(ir, then_node)?;
        let r1 = self.code.last_reg();
        let then_term = self.flow.terminated();
        self.flow.set_terminated(false);
        let out = match t1 {
            Some(t) if t != TY_NIL => {
                let o = self.new_reg(t);
                self.mov_slot(o, r1, t, sp);
                Some(o)
            }
            _ => None,
        };
        self.jmp(l_end);
        self.code.bind_lab(l_else);
        let else_node = rest.get(1).copied();
        let (t2, _r2) = match else_node {
            Some(els) => match ir.node(els).kind {
                Kind::IfStmt { .. } => (self.lower_if_value(ir, els)?, self.code.last_reg()),
                _ => (self.lower_block_value(ir, els)?, self.code.last_reg()),
            },
            None => (None, self.code.last_reg()),
        };
        let r2 = self.code.last_reg();
        let else_term = self.flow.terminated();
        self.flow.set_terminated(saved || (then_term && else_term));
        let mut value: Option<TypeId> = None;
        match (t1, t2) {
            (Some(a), Some(b)) => {
                if a != TY_NIL {
                    if let Some(o) = out {
                        if a == b {
                            self.mov_slot(o, r2, b, sp);
                        }
                        self.code.set_last_reg(o);
                    }
                }
                value = Some(a);
            }
            (Some(a), None) => {
                if a != TY_NIL {
                    if let Some(o) = out {
                        self.code.set_last_reg(o);
                    }
                }
                value = Some(a);
            }
            (None, Some(b)) => {
                if b != TY_NIL {
                    let o = self.new_reg(b);
                    self.mov_slot(o, r2, b, sp);
                    self.code.set_last_reg(o);
                }
                value = Some(b);
            }
            (None, None) => {}
        }
        self.code.bind_lab(l_end);
        Ok(value)
    }

    fn lower_if_expr_inner(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        cond: IrNode,
        rest: &[IrNode],
        has_else: bool,
    ) -> TcResult<Option<TypeId>> {
        let sp = ir.span(node);
        let _ = self.lower_expr(ir, cond)?;
        let cond_reg = self.code.last_reg();
        if let Some(bits) = self.folded_cond(cond_reg) {
            let saved = self.flow.terminated();
            self.flow.set_terminated(false);
            let value = if bits != 0 {
                match rest.first().copied() {
                    Some(n) => {
                        let raw = self.lower_expr(ir, n)?;
                        if self.flow.terminated() {
                            None
                        } else {
                            Some(raw)
                        }
                    }
                    None => None,
                }
            } else if has_else {
                match rest.first().copied() {
                    Some(n) => {
                        if matches!(ir.node(n).kind, Kind::IfExpr { .. }) {
                            self.lower_if_expr_inner_stored(ir, n)?
                        } else {
                            let raw = self.lower_expr(ir, n)?;
                            if self.flow.terminated() {
                                None
                            } else {
                                Some(raw)
                            }
                        }
                    }
                    None => None,
                }
            } else {
                None
            };
            self.flow.set_terminated(saved);
            return Ok(value);
        }
        let l_then = self.code.new_lab();
        let l_else = self.code.new_lab();
        let l_end = self.code.new_lab();
        self.br(cond_reg, l_then, l_else);
        self.code.bind_lab(l_then);
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let then_node = rest.first().copied().ok_or(())?;
        let raw1 = self.lower_expr(ir, then_node)?;
        let r1 = self.code.last_reg();
        let then_term = self.flow.terminated();
        self.flow.set_terminated(false);
        let t1 = if then_term { None } else { Some(raw1) };
        let out = match t1 {
            Some(t) if t != TY_NIL => {
                let o = self.new_reg(t);
                self.mov_slot(o, r1, t, sp);
                Some(o)
            }
            _ => None,
        };
        self.jmp(l_end);
        self.code.bind_lab(l_else);
        let t2 = if has_else {
            match rest.get(1).copied() {
                Some(els) => {
                    if matches!(ir.node(els).kind, Kind::IfExpr { .. }) {
                        self.lower_if_expr_inner_stored(ir, els)?
                    } else {
                        let t = self.lower_expr(ir, els)?;
                        let term = self.flow.terminated();
                        if term {
                            None
                        } else {
                            Some(t)
                        }
                    }
                }
                None => Some(TY_NIL),
            }
        } else {
            Some(TY_NIL)
        };
        self.flow.set_terminated(saved);
        let r2 = self.code.last_reg();
        let value: Option<TypeId> = match (t1, t2) {
            (Some(a), Some(b)) => {
                if a != TY_NIL {
                    if let Some(o) = out {
                        if a == b {
                            self.mov_slot(o, r2, b, sp);
                        }
                        self.code.set_last_reg(o);
                    }
                }
                Some(a)
            }
            (Some(a), None) => {
                if a != TY_NIL {
                    if let Some(o) = out {
                        self.code.set_last_reg(o);
                    }
                }
                Some(a)
            }
            (None, Some(b)) => {
                if b != TY_NIL {
                    let o = self.new_reg(b);
                    self.mov_slot(o, r2, b, sp);
                    self.code.set_last_reg(o);
                }
                Some(b)
            }
            (None, None) => None,
        };
        self.code.bind_lab(l_end);
        match value {
            Some(t) if t != TY_NIL => {
                let rr = self.code.last_reg();
                let fresh = self.new_reg(t);
                self.mov_slot(fresh, rr, t, sp);
                Ok(value)
            }
            _ => Ok(value),
        }
    }

    fn lower_if_expr_inner_stored(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
    ) -> TcResult<Option<TypeId>> {
        let Kind::IfExpr {
            cond,
            rest,
            has_else,
        } = ir.node(node).kind.clone()
        else {
            return Err(());
        };
        self.lower_if_expr_inner(ir, node, cond, &rest, has_else)
    }

    pub(crate) fn lower_if_expr(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        cond: IrNode,
        rest: &[IrNode],
        has_else: bool,
    ) -> TcResult<TypeId> {
        let v = self.lower_if_expr_inner(ir, node, cond, rest, has_else)?;
        Ok(v.unwrap_or(TY_NIL))
    }

    fn lower_pattern_test(
        &mut self,
        plan: &PatternPlan,
        scrut_ty: TypeId,
        scrut_reg: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<u16> {
        match plan {
            PatternPlan::Always => {
                let r = self.new_reg(TY_BOOL);
                self.emit(Op::ConstRaw { dst: r, bits: 1 }, sp);
                Ok(r)
            }
            PatternPlan::Never => {
                let r = self.new_reg(TY_BOOL);
                self.emit(Op::ConstRaw { dst: r, bits: 0 }, sp);
                Ok(r)
            }
            PatternPlan::Lit {
                lit,
                ty,
                scrut_ty: sty,
            } => {
                let _ = sty;
                let lty = self.ty(ty)?;
                let _ = self.lower_lit(lit, ty.clone(), sp)?;
                let lreg = self.code.last_reg();
                let _ = lty;
                let r = self.new_reg(TY_BOOL);
                match self.types.table().kind(scrut_ty).clone() {
                    TyKind::Prim(p) => {
                        self.emit(cmpop(CmpOp::Eq, p, r, scrut_reg, lreg), sp);
                    }
                    TyKind::Str => {
                        self.emit(
                            Op::StrCmp {
                                eq: true,
                                dst: r,
                                a: scrut_reg,
                                b: lreg,
                            },
                            sp,
                        );
                    }
                    _ => return Err(()),
                }
                Ok(r)
            }
            PatternPlan::Enum { enum_ty, member } => {
                let ety = self.ty(enum_ty)?;
                let mreg = self.new_reg(ety);
                self.emit(
                    Op::EnumNew {
                        dst: mreg,
                        ty: ety,
                        member: *member,
                    },
                    sp,
                );
                let r = self.new_reg(TY_BOOL);
                self.emit(
                    Op::RefEq {
                        eq: true,
                        dst: r,
                        a: scrut_reg,
                        b: mreg,
                    },
                    sp,
                );
                Ok(r)
            }
        }
    }

    pub(crate) fn lower_when(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        scrut: IrNode,
        result_key: Option<&TypeKey>,
        arms: &[WhenArmIr],
        as_stmt: bool,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let st = self.lower_expr(ir, scrut)?;
        let scrut_reg = self.code.last_reg();
        let result_ty = match result_key {
            Some(k) => self.ty(k)?,
            None => TY_NIL,
        };
        let result_reg = if result_ty != TY_NIL {
            Some(self.new_reg(result_ty))
        } else {
            None
        };
        let l_end = self.code.new_lab();
        let mut all_terminate = !arms.is_empty();
        for arm in arms {
            let l_arm = self.code.new_lab();
            let l_next_arm = self.code.new_lab();
            for (pi, p) in arm.pats.iter().enumerate() {
                let matched = self.lower_pattern_test(p, st, scrut_reg, sp)?;
                let last = pi == arm.pats.len() - 1;
                if last {
                    self.br(matched, l_arm, l_next_arm);
                } else {
                    let l_next_pat = self.code.new_lab();
                    self.br(matched, l_arm, l_next_pat);
                    self.code.bind_lab(l_next_pat);
                }
            }
            self.code.bind_lab(l_arm);
            let arm_saved = self.flow.terminated();
            self.flow.set_terminated(false);
            let bt = self.lower_expr(ir, arm.body)?;
            let _ = bt;
            all_terminate &= self.flow.terminated();
            self.flow.set_terminated(arm_saved);
            if result_ty != TY_NIL {
                let rr = result_reg.unwrap();
                let src = self.code.last_reg();
                if self.types.table().is_ref(result_ty) {
                    self.emit(Op::MovRef { dst: rr, src }, sp);
                } else {
                    self.emit(Op::Mov { dst: rr, src }, sp);
                }
            }
            self.jmp(l_end);
            self.code.bind_lab(l_next_arm);
        }
        self.code.bind_lab(l_end);
        if as_stmt {
            self.flow.set_terminated(all_terminate);
        }
        if let Some(rr) = result_reg {
            let out = self.new_reg(result_ty);
            if self.types.table().is_ref(result_ty) {
                self.emit(Op::MovRef { dst: out, src: rr }, sp);
            } else {
                self.emit(Op::Mov { dst: out, src: rr }, sp);
            }
            Ok(result_ty)
        } else {
            Ok(TY_NIL)
        }
    }
}
