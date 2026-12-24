//! Assignment: `compile_assign`'s target forms — the path chain, the local, the field, the index/map entry — under the const law, and the compound `op=` lowering.

use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    pub(crate) fn compile_assign(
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

    /// The path-chain target (`p.x = 4`, `p.x.y = 4`): the head must be
    /// a local; the GetF chain rides the field laws hop by hop, and the
    /// last hop takes the write dials before the store.
    fn assign_path_chain(
        &mut self,
        segs: &[PathSeg],
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        // `p.x = 4`: the head must be a local; build the GetF chain,
        // assign the last field
        if segs[0].generics.is_empty() {
            if let Some(l) = self.fn_scope.lookup(segs[0].name.ident).cloned() {
                // the chain head: a promoted binding loads its
                // shared cell's value first (the capture law's
                // accessor); an ordinary one chains off its
                // register raw, as before. The const law is
                // SHALLOW: writes through the binding are not
                // the binding's own reassignment — no head
                // check here.
                let mut cur = if l.cell().is_some() {
                    self.read_local(&l, sp)
                } else {
                    l.reg()
                };
                let mut cur_ty = l.ty();
                // the law: the chain never peels — a nullable
                // head demands the assert (`f!.x = 4`; the
                // assert rides the chain head)
                self.demand_assert(cur_ty, sp)?;
                for seg in &segs[1..segs.len() - 1] {
                    // the law: a nullable mid-chain demands the
                    // assert at its own layer (`p!.next!.f = v`)
                    self.demand_assert(cur_ty, sp)?;
                    // the check's placeholder world: a field write
                    // through a `#<param>` value defers to the
                    // instantiating compile
                    if self.placeholder_head(cur_ty) {
                        let _ = self.compile_expr(value, None)?;
                        return Ok(());
                    }
                    let TyKind::Struct { fields } = self.types.table().kind(cur_ty).clone() else {
                        // the quiet-audit law: a poison chain
                        // head (or a poison mid-chain field)
                        // already diagnosed at its own failure —
                        // the non-record verdict stays silent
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
                                self.types.name(cur_ty),
                                self.spelling(seg.name)
                            ),
                        );
                        return Err(());
                    };
                    // the visibility law rides each GetF hop too
                    if let Some(msg) = self.pkg_scope.field_vis_err(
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
                    let dst = self.new_reg(fty);
                    self.emit(
                        Op::GetF {
                            dst,
                            obj: cur,
                            field: fidx as u32,
                            repr: self.types.table().repr_of(fty),
                        },
                        sp,
                    );
                    cur = dst;
                    cur_ty = fty;
                }
                let last = &segs[segs.len() - 1];
                if self.placeholder_head(cur_ty) {
                    let _ = self.compile_expr(value, None)?;
                    return Ok(());
                }
                let TyKind::Struct { fields } = self.types.table().kind(cur_ty).clone() else {
                    // the quiet-audit law: a poison chain is silent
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
                            self.types.name(cur_ty),
                            self.spelling(last.name)
                        ),
                    );
                    return Err(());
                };
                // the final SetF target takes the dial: the WRITE
                // is the visibility's test; then THE CONST FIELD
                // LAW's gate — the caller's gates precede `store_field`,
                // so plain `=` and compound `op=` refuse identically
                if let Some(msg) = self.pkg_scope.field_vis_err(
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
                        .field_write_err(self.types, cur_ty, last.name.ident)
                {
                    self.build.err(sp, msg);
                    return Err(());
                }
                let fty = fields[fidx].ty;
                self.store_field(cur, cur_ty, fidx as u32, fty, op, value, sp)?;
                return Ok(());
            }
        }
        self.build.err(sp, "invalid assignment target");
        Err(())
    }

    /// The single-name target (`x = v`): the const law's
    /// direct-reassign gate, the f-string in-place form, the widening
    /// verdict, and the capture law's write path.
    fn assign_local(
        &mut self,
        name_sp: Name,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let name = name_sp.ident;
        let Some(l) = self.fn_scope.lookup(name).cloned() else {
            if self.fn_scope.is_poisoned(name) {
                return Err(()); // the failed `let` is already diagnosed
            }
            self.build
                .err(sp, format!("unknown name `{}`", self.spelling(name_sp)));
            return Err(());
        };
        if l.is_const() {
            // the const law: the DIRECT reassign lane is the
            // only error — `x = ..` on a `const` binding.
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
                // `s = f"{s}{..}"` builds into `s` in place (amortized
                // growth, no copy of the growing prefix each step);
                // see `compile_fstr_into`. A promoted binding skips
                // the in-place form: the concat must land in the
                // cell, not in the register that holds the cell.
                if l.cell().is_none()
                    && l.ty() == TY_STR
                    && self.try_accumulate_fstr(value, name, l.reg(), sp)?
                {
                    return Ok(());
                }
                let t = self.compile_expr(value, Some(l.ty()))?;
                // implicit widening at the assignment:
                // a concrete value coerces to a trait-typed binding
                if !self.widens_val(value, t, l.ty()) {
                    self.build.err(
                        sp,
                        format!(
                            "assignment type mismatch: `{}` vs `{}`",
                            self.types.name(l.ty()),
                            self.types.name(t)
                        ),
                    );
                }
                // the capture law's write path: a promoted
                // binding stores into its shared cell (`SetF`),
                // an ordinary one takes the value's handle (the
                // sharing law — a share, never a copy)
                let src = self.code.last_reg();
                self.write_local(name, src, sp);
                // origin counting: a concrete value
                // re-pins the origin; anything else erases it —
                // a stale origin could statically bind the WRONG
                // impl, which must be unrepresentable
                let origins = if t != l.ty()
                    && !matches!(self.types.table().kind(t), TyKind::IfaceObj { .. })
                {
                    vec![t]
                } else {
                    Vec::new()
                };
                self.fn_scope.set_origins(name, origins);
                // async weave: mirror the write into
                // the frame cell — the park's ret releases
                // registers, the fields are what survive
                self.mirror_local(name, sp);
            }
            Some(bin) => {
                // compound form: the accumulator reads through
                // the capture law's accessor, the result stores
                // through the write path
                let cur = self.read_local(&l, sp);
                let t = self.compile_expr(value, Some(l.ty()))?;
                // the quiet-audit law: a poison binding skips the
                // verdict; a placeholder side defers (the plain form
                // above rides the widens door, already silent)
                if t != l.ty() && !self.verdict_deferred(t, l.ty()) {
                    self.build.err(
                        sp,
                        format!(
                            "assignment type mismatch: `{}` vs `{}`",
                            self.types.name(l.ty()),
                            self.types.name(t)
                        ),
                    );
                }
                let val_reg = self.code.last_reg();
                let res = self.new_reg(l.ty());
                self.emit_compound(bin, l.ty(), cur, val_reg, res, sp)?;
                // res is freshly computed (arith) — a handle move
                self.write_local(name, res, sp);
                // async weave: mirror the write (above)
                self.mirror_local(name, sp);
            }
        }
        Ok(())
    }

    /// The postfix field target (`s.f = v`): the receiver resolves, the
    /// write dials turn, the store.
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
        let rreg = self.code.last_reg();
        // the law: the write never peels — `p.f = ..` through a
        // nullable demands the assert (`p!.f = ..`, the assert
        // rides the chain head)
        self.demand_assert(rt, sp)?;
        // the quiet-audit law (receiver silence): a field WRITE on
        // the poison row resolves nothing, diagnoses nothing
        if self.types.is_err(rt) {
            return Err(());
        }
        // the check's placeholder world: a field write through a
        // `#<param>` value defers to the instantiating compile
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
                    self.types.name(rt),
                    self.spelling(name_sp)
                ),
            );
            return Err(());
        };
        // the member-visibility law: the postfix write takes the
        // dial like the path form (structs exempt by law); then THE
        // CONST FIELD LAW's gate — before `match op`, so `=` and
        // `op=` refuse identically
        if let Some(msg) = self.pkg_scope.field_vis_err(
            self.module(),
            self.types,
            rt,
            name,
            self.spelling(name_sp),
        ) {
            self.build.err(sp, msg);
            return Err(());
        }
        if let Some(msg) = self.pkg_scope.field_write_err(self.types, rt, name) {
            self.build.err(sp, msg);
            return Err(());
        }
        let fty = fields[fidx].ty;
        self.store_field(rreg, rt, fidx as u32, fty, op, value, sp)?;
        Ok(())
    }

    /// The index target (`t[k] = v`): the receiver resolves, then the
    /// map entry or the sequence element lane.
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
        let rreg = self.code.last_reg();
        // the law: the indexee never peels — `xs[i] = ..` through
        // a nullable demands the assert (`xs![i] = ..`)
        self.demand_assert(rt, sp)?;
        // the quiet-audit law: a poison indexee already diagnosed at
        // its own failure — the sequence verdict stays silent
        if self.types.is_err(rt) {
            return Err(());
        }
        // a map target is the keyed table: the index is `K`, the
        // written value is `V`. The write is exactly `put` (the
        // unit map takes the key alone); a compound is exactly
        // `t[k] = t[k]! op v` — the ordinary `?V` assert, the
        // operator on `V`, the `MakeOpt` box, the `TablePut`.
        if self
            .assign_map_entry(rt, rreg, idx, op, value, sp)?
            .is_some()
        {
            return Ok(());
        }
        self.assign_element(rt, rreg, idx, op, value, sp)
    }

    /// The map-entry lane (`t[k] = v` on a map): the write is exactly
    /// `put`, the compound boxes the result back. Answers `None` when
    /// the receiver is not a map — not this lane's target.
    fn assign_map_entry(
        &mut self,
        rt: TypeId,
        rreg: u16,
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
                        self.types.name(key),
                        self.types.name(it)
                    ),
                );
            }
            let kreg = self.code.last_reg();
            match op {
                None => {
                    let t = self.compile_expr(value, Some(val))?;
                    if t != val && !self.verdict_deferred(t, val) {
                        self.build.err(
                            sp,
                            format!(
                                "map value is `{}`, found `{}`",
                                self.types.name(val),
                                self.types.name(t)
                            ),
                        );
                    }
                    let mut argv = vec![kreg];
                    if val != TY_NIL {
                        let vreg = self.code.last_reg();
                        let opt = TypeComposing::opt(val).intern(self.types, self.names);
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
                    if val == TY_NIL {
                        self.build.err(sp, "a unit map has no value to compound");
                        return Err(());
                    }
                    // the read half: `TableGet` answers the stored
                    // `?V`; the ordinary assert peels it (a missing
                    // key traps `NilDeref` at the map index)
                    let opt = TypeComposing::opt(val).intern(self.types, self.names);
                    let box_reg = self.new_reg(opt);
                    {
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
                    }
                    let (payload_ty, payload) = self.deref_one(opt, box_reg, sp)?;
                    let t = self.compile_expr(value, Some(val))?;
                    if t != val && !self.verdict_deferred(t, val) {
                        self.build.err(
                            sp,
                            format!(
                                "map value is `{}`, found `{}`",
                                self.types.name(val),
                                self.types.name(t)
                            ),
                        );
                    }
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
            return Ok(Some(()));
        }
        Ok(None)
    }

    /// The sequence-element lane (`xs[i] = v` on `[T]`): the write is
    /// `emit_slice_set`, the compound riding `emit_slice_get`.
    fn assign_element(
        &mut self,
        rt: TypeId,
        rreg: u16,
        idx: ExprRef,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        // the check's placeholder world: an index write through a
        // `#<param>` value defers to the instantiating compile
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
                    self.types.name(rt)
                ),
            );
            return Err(());
        };
        let elem = info.elem;
        let it = self.compile_expr(idx, Some(TY_I32))?;
        if it != TY_I32 && !self.verdict_deferred(it, TY_I32) {
            self.build.err(sp, "index must be i32");
        }
        let ireg = self.code.last_reg();
        match op {
            None => {
                let t = self.compile_expr(value, Some(elem))?;
                // the quiet-audit law: poison or placeholder sides defer
                if t != elem && !self.verdict_deferred(t, elem) {
                    self.build.err(sp, "element assignment type mismatch");
                }
                let vreg = self.code.last_reg();
                self.emit_slice_set(rreg, ireg, vreg, &info, sp)?;
            }
            Some(bin) => {
                let cur = self.emit_slice_get(rreg, ireg, &info, sp)?;
                // the law: the accumulator never peels — a
                // `?T` element's compound assign demands the
                // assert first
                self.demand_assert(elem, sp)?;
                let cty = elem;
                let t = self.compile_expr(value, Some(cty))?;
                // the quiet-audit law: poison or placeholder sides defer
                if t != cty && !self.verdict_deferred(t, cty) {
                    self.build.err(sp, "element assignment type mismatch");
                }
                let val_reg = self.code.last_reg();
                let res = self.new_reg(cty);
                self.emit_compound(bin, cty, cur, val_reg, res, sp)?;
                let res = self.coerce_to(cty, elem, res, sp);
                self.emit_slice_set(rreg, ireg, res, &info, sp)?;
            }
        }
        Ok(())
    }

    /// THE field store — one recipe for the two writers (the chain tail
    /// and `assign_field`): the plain form compiles the value, checks
    /// the verdict, and writes `Op::SetF`; the compound form reads the
    /// accumulator (`Op::GetF`), asserts, compiles the value, computes
    /// the `op=`, coerces back, and writes. The caller has resolved the
    /// field and taken the visibility dials. (`obj_ty` rides along
    /// unread — the store reads only the field's own type.)
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    fn store_field(
        &mut self,
        obj: u16,
        _obj_ty: TypeId,
        fidx: u32,
        fty: TypeId,
        op: Option<rut_ast::BinOp>,
        value: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        match op {
            None => {
                let t = self.compile_expr(value, Some(fty))?;
                // the quiet-audit law: poison or placeholder sides defer
                if t != fty && !self.verdict_deferred(t, fty) {
                    self.build.err(sp, "field assignment type mismatch");
                }
                self.emit(
                    Op::SetF {
                        obj,
                        field: fidx,
                        val: self.code.last_reg(),
                        repr: self.types.table().repr_of(fty),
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
                        repr: self.types.table().repr_of(fty),
                    },
                    sp,
                );
                // the law: the accumulator never
                // peels — a `?T` field's compound
                // assign demands the assert first
                self.demand_assert(fty, sp)?;
                let cty = fty;
                let t = self.compile_expr(value, Some(cty))?;
                // the quiet-audit law: poison or placeholder sides defer
                if t != cty && !self.verdict_deferred(t, cty) {
                    self.build.err(sp, "assignment type mismatch");
                }
                let val_reg = self.code.last_reg();
                let res = self.new_reg(cty);
                self.emit_compound(bin, cty, cur_v, val_reg, res, sp)?;
                let res = self.coerce_to(cty, fty, res, sp);
                self.emit(
                    Op::SetF {
                        obj,
                        field: fidx,
                        val: res,
                        repr: self.types.table().repr_of(fty),
                    },
                    sp,
                );
            }
        }
        Ok(())
    }

    /// Validate a compound-assignment operator against `ty`, answering
    /// the primitive it computes on. The quiet-audit law: the poison
    /// row is silent. Shared by the lowering emitter and the Phase 2
    /// map type check (which must not emit the op).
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
                    // the quiet-audit law: the poison row is silent
                    if !self.types.is_err(ty) {
                        self.build.err(
                            sp,
                            format!("arithmetic needs numbers — found `{}`", self.types.name(ty)),
                        );
                    }
                    return Err(());
                };
                Ok(prim)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let Some(prim) = prim.filter(|p| p.is_int()) else {
                    // the quiet-audit law: the poison row is silent
                    if !self.types.is_err(ty) {
                        self.build.err(
                            sp,
                            format!(
                                "bit operations need integers — found `{}`",
                                self.types.name(ty)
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

    pub(crate) fn emit_compound(
        &mut self,
        bin: rut_ast::BinOp,
        ty: TypeId,
        a: u16,
        b: u16,
        dst: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        use rut_ast::BinOp::*;
        // the check's placeholder world: a compound operation on a
        // `#<param>` value defers to the instantiating compile
        if self.placeholder_head(ty) {
            self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
            return Ok(());
        }
        let prim = self.compound_prim(bin, ty, sp)?;
        match bin {
            Add | Sub | Mul | Div | Mod => {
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
                let bop = match bin {
                    BitAnd => BitOp::And,
                    BitOr => BitOp::Or,
                    BitXor => BitOp::Xor,
                    Shl => BitOp::Shl,
                    _ => BitOp::Shr,
                };
                self.emit(bitop(bop, prim, dst, a, b), sp);
            }
            // `compound_prim` already refused this family
            And | Or | Eq | Ne | Lt | Gt | Le | Ge => unreachable!(),
        }
        Ok(())
    }
}
