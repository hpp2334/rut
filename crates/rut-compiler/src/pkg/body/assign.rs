//! Assignment: `compile_assign`'s target forms — the path chain, the local, the field, the index/map entry — under the const law; typecheck only.

use super::*;
use crate::pkg::body::slice::SliceSource;
use crate::pkg::state::TypeComposing;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_assign_inner(
        &mut self,
        _node: ExprRef,
        op: Option<rut_ast::BinOp>,
        target: ExprRef,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let target_segs: Option<Vec<PathSeg>> = match target {
            ExprRef::Path(h) => Some(h.get(self.ast()).segs.clone()),
            _ => None,
        };
        if let Some(segs) = target_segs {
            if segs.len() >= 2 {
                return self.assign_path_chain(&segs, op, value, sp);
            }
            if segs.len() == 1 {
                return self.assign_local(segs[0].name, op, value, sp);
            }
        } else if let ExprRef::Field(fh) = target {
            return self.assign_field(fh, op, value, sp);
        } else if let ExprRef::Index(ih) = target {
            return self.assign_index(ih, op, value, sp);
        }
        self.build.err(sp, "invalid assignment target");
        Err(())
    }

    fn assign_path_chain(
        &mut self,
        segs: &[PathSeg],
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if segs[0].generics.is_empty() {
            if let Some((_, l)) = self.fn_scope.lookup(segs[0].name.ident) {
                let ty = l.ty();
                let mut cur_ty = ty;
                self.demand_assert(cur_ty, sp)?;
                for seg in &segs[1..segs.len() - 1] {
                    self.demand_assert(cur_ty, sp)?;
                    if self.placeholder_head(cur_ty) {
                        let _ = self.compile_expr(value, None)?;
                        return Ok(());
                    }
                    let TyKind::Struct { fields } = self.types.table().kind(cur_ty).clone() else {
                        if !self.types.is_err(cur_ty) {
                            self.build.err(sp, "field assignment through a non-record");
                        }
                        return Err(());
                    };
                    let Some(fidx) = fields.iter().position(|f| f.name.id == seg.name.ident) else {
                        self.build.err(
                            sp,
                            format!(
                                "`{}` has no field `{}`",
                                self.ty_name(cur_ty),
                                self.spelling(seg.name)
                            ),
                        );
                        return Err(());
                    };
                    if let Some(msg) = self.pkg_scope.field_vis_err(
                        self.inputs,
                        self.build,
                        self.module(),
                        self.types,
                        cur_ty,
                        seg.name.ident,
                        self.spelling(seg.name),
                    ) {
                        self.build.err(sp, msg);
                        return Err(());
                    }
                    let fty = fields[fidx].ty;
                    cur_ty = fty;
                }
                let last = &segs[segs.len() - 1];
                if self.placeholder_head(cur_ty) {
                    let _ = self.compile_expr(value, None)?;
                    return Ok(());
                }
                let TyKind::Struct { fields } = self.types.table().kind(cur_ty).clone() else {
                    if !self.types.is_err(cur_ty) {
                        self.build.err(sp, "field assignment through a non-record");
                    }
                    return Err(());
                };
                let Some(fidx) = fields.iter().position(|f| f.name.id == last.name.ident) else {
                    self.build.err(
                        sp,
                        format!(
                            "`{}` has no field `{}`",
                            self.ty_name(cur_ty),
                            self.spelling(last.name)
                        ),
                    );
                    return Err(());
                };
                if let Some(msg) = self.pkg_scope.field_vis_err(
                    self.inputs,
                    self.build,
                    self.module(),
                    self.types,
                    cur_ty,
                    last.name.ident,
                    self.spelling(last.name),
                ) {
                    self.build.err(sp, msg);
                    return Err(());
                }
                if let Some(msg) =
                    self.pkg_scope
                        .field_write_err(self.inputs, self.types, cur_ty, last.name.ident)
                {
                    self.build.err(sp, msg);
                    return Err(());
                }
                let fty = fields[fidx].ty;
                self.store_field(cur_ty, fidx as u32, fty, op, value, sp)?;
                return Ok(());
            }
        }
        self.build.err(sp, "invalid assignment target");
        Err(())
    }

    fn assign_local(
        &mut self,
        name_sp: Name,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let name = name_sp.ident;
        let Some((_, l)) = self.fn_scope.lookup(name).map(|(lr, l)| (lr, l.clone())) else {
            if self.fn_scope.is_poisoned(name) {
                return Err(());
            }
            self.build
                .err(sp, format!("unknown name `{}`", self.spelling(name_sp)));
            return Err(());
        };
        if l.is_const() {
            self.build.err(
                sp,
                format!(
                    "cannot reassign `{}` — a `const` binding is not reassignable",
                    self.spelling(name_sp)
                ),
            );
            return Err(());
        }
        match op {
            None => {
                if l.ty() == TY_STR && self.try_accumulate_fstr(value, name, sp)? {
                    return Ok(());
                }
                let t = self.compile_expr(value, Some(l.ty()))?;
                if !self.widens_val(value, t, l.ty()) {
                    self.build.err(
                        sp,
                        format!(
                            "assignment type mismatch: `{}` vs `{}`",
                            self.ty_name(l.ty()),
                            self.ty_name(t)
                        ),
                    );
                }
                let origins = if t != l.ty()
                    && !matches!(self.types.table().kind(t), TyKind::IfaceObj { .. })
                {
                    vec![t]
                } else {
                    Vec::new()
                };
                self.fn_scope.set_origins(name, origins);
            }
            Some(bin) => {
                let t = self.compile_expr(value, Some(l.ty()))?;
                if t != l.ty() && !self.verdict_deferred(t, l.ty()) {
                    self.build.err(
                        sp,
                        format!(
                            "assignment type mismatch: `{}` vs `{}`",
                            self.ty_name(l.ty()),
                            self.ty_name(t)
                        ),
                    );
                }
                self.check_compound(bin, l.ty(), sp)?;
            }
        }
        Ok(())
    }

    fn assign_field(
        &mut self,
        fh: Handle<FieldNode>,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let (recv, name_sp) = {
            let f = fh.get(self.ast());
            (f.recv, f.name)
        };
        let name = name_sp.ident;
        let rt = self.compile_expr(recv, None)?;
        self.demand_assert(rt, sp)?;
        if self.types.is_err(rt) {
            return Err(());
        }
        if self.placeholder_head(rt) {
            let _ = self.compile_expr(value, None)?;
            return Ok(());
        }
        let TyKind::Struct { fields } = self.types.table().kind(rt).clone() else {
            self.build
                .err(sp, "field assignment needs a struct receiver");
            return Err(());
        };
        let Some(fidx) = fields.iter().position(|f| f.name.id == name) else {
            self.build.err(
                sp,
                format!(
                    "`{}` has no field `{}`",
                    self.ty_name(rt),
                    self.spelling(name_sp)
                ),
            );
            return Err(());
        };
        if let Some(msg) = self.pkg_scope.field_vis_err(
            self.inputs,
            self.build,
            self.module(),
            self.types,
            rt,
            name,
            self.spelling(name_sp),
        ) {
            self.build.err(sp, msg);
            return Err(());
        }
        if let Some(msg) = self
            .pkg_scope
            .field_write_err(self.inputs, self.types, rt, name)
        {
            self.build.err(sp, msg);
            return Err(());
        }
        let fty = fields[fidx].ty;
        self.store_field(rt, fidx as u32, fty, op, value, sp)?;
        Ok(())
    }

    fn assign_index(
        &mut self,
        ih: Handle<IndexNode>,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let (recv, idx) = {
            let f = ih.get(self.ast());
            (f.recv, f.idx)
        };
        let rt = self.compile_expr(recv, None)?;
        self.demand_assert(rt, sp)?;
        if self.types.is_err(rt) {
            return Err(());
        }
        if self.assign_map_entry(rt, idx, op, value, sp)?.is_some() {
            return Ok(());
        }
        self.assign_element(rt, idx, op, value, sp)
    }

    fn assign_map_entry(
        &mut self,
        rt: TypeId,
        idx: ExprRef,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<()>> {
        if let TyKind::Map { key, val } = *self.types.table().kind(rt) {
            let it = self.compile_expr(idx, Some(key))?;
            if it != key && !self.verdict_deferred(it, key) {
                self.build.err(
                    sp,
                    format!(
                        "map key is `{}`, found `{}`",
                        self.ty_name(key),
                        self.ty_name(it)
                    ),
                );
            }
            match op {
                None => {
                    let t = self.compile_expr(value, Some(val))?;
                    if t != val && !self.verdict_deferred(t, val) {
                        self.build.err(
                            sp,
                            format!(
                                "map value is `{}`, found `{}`",
                                self.ty_name(val),
                                self.ty_name(t)
                            ),
                        );
                    }
                    if val != TY_NIL {
                        // the stored slot's `?V` row (lowering boxes into it)
                        let _ = TypeComposing::opt(val).intern(self.types, self.names);
                    }
                }
                Some(bin) => {
                    if val == TY_NIL {
                        self.build.err(sp, "a unit map has no value to compound");
                        return Err(());
                    }
                    let opt = TypeComposing::opt(val).intern(self.types, self.names);
                    let payload_ty = match self.types.table().kind(opt).clone() {
                        TyKind::Opt { elem } => elem,
                        _ => val,
                    };
                    let t = self.compile_expr(value, Some(val))?;
                    if t != val && !self.verdict_deferred(t, val) {
                        self.build.err(
                            sp,
                            format!(
                                "map value is `{}`, found `{}`",
                                self.ty_name(val),
                                self.ty_name(t)
                            ),
                        );
                    }
                    self.check_compound(bin, payload_ty, sp)?;
                }
            }
            return Ok(Some(()));
        }
        Ok(None)
    }

    fn assign_element(
        &mut self,
        rt: TypeId,
        idx: ExprRef,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if self.placeholder_head(rt) {
            let _ = self.compile_expr(idx, Some(TY_I32))?;
            let _ = self.compile_expr(value, None)?;
            return Ok(());
        }
        let Some(info) = self.slice_info(rt) else {
            self.build.err(
                sp,
                format!(
                    "index assignment needs a sequence ([T]) — found `{}`",
                    self.ty_name(rt)
                ),
            );
            return Err(());
        };
        let elem = info.elem;
        let it = self.compile_expr(idx, Some(TY_I32))?;
        if it != TY_I32 && !self.verdict_deferred(it, TY_I32) {
            self.build.err(sp, "index must be i32");
        }
        match op {
            None => {
                let t = self.compile_expr(value, Some(elem))?;
                if t != elem && !self.verdict_deferred(t, elem) {
                    self.build.err(sp, "element assignment type mismatch");
                }
                if matches!(info.source, SliceSource::Str | SliceSource::Bytes) {
                    self.build.err(
                        sp.range(sp.value.lo, sp.value.lo + 1),
                        "`str`/`bytes` are immutable — element assignment is not allowed",
                    );
                    return Err(());
                }
            }
            Some(bin) => {
                self.demand_assert(elem, sp)?;
                let cty = elem;
                let t = self.compile_expr(value, Some(cty))?;
                if t != cty && !self.verdict_deferred(t, cty) {
                    self.build.err(sp, "element assignment type mismatch");
                }
                self.check_compound(bin, cty, sp)?;
                if matches!(info.source, SliceSource::Str | SliceSource::Bytes) {
                    self.build.err(
                        sp.range(sp.value.lo, sp.value.lo + 1),
                        "`str`/`bytes` are immutable — element assignment is not allowed",
                    );
                    return Err(());
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape
    fn store_field(
        &mut self,
        _obj_ty: TypeId,
        _fidx: u32,
        fty: TypeId,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        match op {
            None => {
                let t = self.compile_expr(value, Some(fty))?;
                if t != fty && !self.verdict_deferred(t, fty) {
                    self.build.err(sp, "field assignment type mismatch");
                }
            }
            Some(bin) => {
                self.demand_assert(fty, sp)?;
                let cty = fty;
                let t = self.compile_expr(value, Some(cty))?;
                if t != cty && !self.verdict_deferred(t, cty) {
                    self.build.err(sp, "assignment type mismatch");
                }
                self.check_compound(bin, cty, sp)?;
            }
        }
        Ok(())
    }

    fn compound_prim(
        &mut self,
        bin: rut_ast::BinOp,
        ty: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<PrimTy> {
        use rut_ast::BinOp::*;
        let prim = if let TyKind::Prim(p) = self.types.table().kind(ty) {
            Some(*p)
        } else {
            None
        };
        match bin {
            Add | Sub | Mul | Div | Mod => {
                let Some(prim) = prim.filter(|p| p.is_int() || p.is_float()) else {
                    if !self.types.is_err(ty) {
                        self.build.err(
                            sp,
                            format!("arithmetic needs numbers — found `{}`", self.ty_name(ty)),
                        );
                    }
                    return Err(());
                };
                Ok(prim)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let Some(prim) = prim.filter(|p| p.is_int()) else {
                    if !self.types.is_err(ty) {
                        self.build.err(
                            sp,
                            format!(
                                "bit operations need integers — found `{}`",
                                self.ty_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                Ok(prim)
            }
            And | Or | Eq | Ne | Lt | Gt | Le | Ge => {
                self.build
                    .err(sp, "this operator has no compound-assignment form");
                Err(())
            }
        }
    }

    pub(crate) fn check_compound(
        &mut self,
        bin: rut_ast::BinOp,
        ty: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if self.placeholder_head(ty) {
            return Ok(());
        }
        let _ = self.compound_prim(bin, ty, sp)?;
        Ok(())
    }
}
