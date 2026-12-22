//! A path read as a value: the bare name, the field chain, the enum member, and the member-value lane — plus module-const loads.

use super::*;
use crate::pkg::body::call::ResolvedHead;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_path(
        &mut self,
        _node: ExprRef,
        segs: Vec<PathSeg>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // single name: local / module const / enum member of... / builtin value
        if let Some(r) = self.read_single_name(&segs, expected, sp)? {
            return Ok(r);
        }
        // `<namespace>::CONST` died with the namespace mechanism —
        // `math::PI` rides the qualified VALUE path's dep-module lane
        // below (`compile_qualified_value`)
        // two segments: local field chain `p.x`, `req.value.reply` — locals
        // shadow type names (a local is a value position)
        if let Some(r) = self.read_field_chain(&segs, sp)? {
            return Ok(r);
        }
        // two segments: Enum.Member value
        if let Some(r) = self.read_enum_member_value(&segs, sp)? {
            return Ok(r);
        }
        // ---- the member-value lane: `T::m` is the member's function
        // pointer (the receiver is its first parameter) ----
        if let Some(r) = self.read_member_value(&segs, expected, sp)? {
            return Ok(r);
        }
        // qualified value path (`mod.CONST`, `mod.Enum.Member`) —
        // the mod walk (phase 3); `None` falls through when the head
        // is not a module of the current scope or its ancestors
        if let Some(r) = self.compile_qualified_value(&segs, expected, sp) {
            return r;
        }
        // a used package's head: uses are the only cross-package door
        if self.ctx.used_pkgs.contains(self.ctx.spelling(segs[0].name)) {
            self.package_head_error(&segs, segs[segs.len() - 1].name, sp);
            return Err(());
        }
        if self.ctx.poisoned(segs[0].name.ident) {
            return Err(()); // the failed `let` is already diagnosed
        }
        self.ctx.err(
            sp,
            format!(
                "unknown name `{}`",
                segs.iter()
                    .map(|s| self.ctx.spelling(s.name).to_string())
                    .collect::<Vec<_>>()
                    .join("::")
            ),
        );
        Err(())
    }

    /// The single-name rung: a local, an own-use const, a module const, a
    /// used constant, a fn value, or the terminal miss. `Ok(None)` — the
    /// path is not a bare name; the caller's rungs carry on.
    fn read_single_name(
        &mut self,
        segs: &[PathSeg],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 1 && segs[0].generics.is_empty() {
            let src_name = segs[0].name;
            let name = src_name.ident;
            if let Some(l) = self.scope.lookup(name).cloned() {
                // inlined `Slice` accessor: `self` is the receiver register
                // itself — no copy (sequence access)
                if let Some((sid, reg)) = self.splice.self_reg() {
                    if sid == name {
                        self.code.set_last_reg(reg);
                        return Ok(Some(l.ty()));
                    }
                }
                // the capture law's read accessor: a promoted binding
                // reads its shared cell, an ordinary one copies its
                // register — ONE funnel for every read
                let _reg = self.read_local(&l, sp);
                return Ok(Some(l.ty()));
            }
            // a bound intrinsic fn in value position — point at the call
            // form
            if name == sym::PANIC && self.ctx.foreign_fn(name).is_some_and(|ef| ef.is_intrinsic) {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is a function — call it: `{}(..)`",
                        self.ctx.spelling(src_name),
                        self.ctx.spelling(src_name)
                    ),
                );
                return Err(());
            }
            // an own-package use binding: the TARGET module's let — the
            // crossing predicate gates, the load-time lane loads (this
            // rung rides ABOVE the module-const arm: `find_module_const` reads the
            // whole unit and would refuse with the qualify error first)
            if let Some(target) = self.ctx.own_use_target(name) {
                if let Some((_, ty_node, init, lvis)) = self.ctx.const_in(target, name) {
                    let from = self.ctx.cur_mod;
                    if !self.ctx.vis_crosses(from, target, lvis) {
                        self.ctx.err(
                            sp,
                            format!(
                                "`{}::{}` — {}",
                                self.ctx.mods.key(target),
                                self.ctx.spelling(src_name),
                                self.ctx
                                    .vis_hint(self.ctx.spelling(src_name), from, target, lvis)
                            ),
                        );
                        return Err(());
                    }
                    // the const's annotation and initializer are the
                    // DECLARING file's nodes — resolve and load under
                    // that file's scope (the declaration's own scope)
                    let saved_mod = self.ctx.cur_mod;
                    self.ctx.enter(init.file);
                    let ty = ty_node
                        .map(|t| self.resolve_type_now(t.value))
                        .unwrap_or(TY_I32);
                    let _reg = self.load_module_const(init, ty, expected, sp)?;
                    self.ctx.cur_mod = saved_mod;
                    return Ok(Some(ty));
                }
            }
            // module const (load-time, M1: literals only)
            if let Some((_, ty_node, init, lvis)) = self.ctx.find_module_const(name).cloned() {
                // a module const of ANOTHER module is not in scope bare
                // (single names resolve in the current module only) —
                // the use fix first (the law's spelling for a legal
                // sibling name), the qualified spelling second
                if self.ctx.mod_of(init.span(self.ctx.files)) != self.ctx.cur_mod {
                    let home = self.ctx.mod_of(init.span(self.ctx.files));
                    let home_key = self.ctx.mods.key(home);
                    let q = home_key.replace('/', "::");
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home_key}` — bind it with `use {q}::{{ {} }}` (or qualify: `{q}::{}`)",
                            self.ctx.spelling(src_name),
                            self.ctx.spelling(src_name),
                            self.ctx.spelling(src_name)
                        ),
                    );
                    return Err(());
                }
                let _ = lvis;
                let ty = ty_node
                    .map(|t| self.resolve_type_now(t.value))
                    .unwrap_or(TY_I32);
                let _reg = self.load_module_const(init, ty, expected, sp)?;
                return Ok(Some(ty));
            }
            // used constant (native modules: `calc::PI`)
            if let Some((ty, bits)) = self.ctx.foreign_const(name) {
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                return Ok(Some(ty));
            }
            // a fn name in VALUE position: the bare fn-path lane —
            // the fn's own value (call-position resolution keeps its
            // fast path; only this fallthrough gains the arm)
            if let Some(r) = self.compile_fn_path_value(name, sp) {
                return r.map(Some);
            }
            if self.ctx.poisoned(name) {
                return Err(()); // the failed `let` is already diagnosed
            }
            // the terminal miss carries the binding hints: another
            // file's `use` bound it (write the use here), or nobody's
            // did (no `use` statement names it)
            let msg = self
                .ctx
                .builtin_spelling_err(src_name)
                .or_else(|| self.ctx.not_in_prelude_scope(src_name))
                .or_else(|| self.ctx.use_elsewhere_hint(src_name))
                .or_else(|| self.ctx.unbound_hint(src_name))
                .unwrap_or_else(|| format!("unknown name `{}`", self.ctx.spelling(src_name)));
            self.ctx.err(sp, msg);
            return Err(());
        }
        Ok(None)
    }

    /// The field-chain rung: `p.x`, `req.value.reply` off a LOCAL chain
    /// head, the no-peel law and the member-visibility law riding each
    /// hop. `Ok(None)` — the head is not a local; the caller's rungs
    /// carry on.
    fn read_field_chain(
        &mut self,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() >= 2 && segs[0].generics.is_empty() {
            if let Some(l) = self.scope.lookup(segs[0].name.ident).cloned() {
                // the chain head: a promoted binding loads its shared
                // cell's value first (the capture law's accessor); an
                // ordinary one chains off its register raw, as before
                let mut cur = if l.cell().is_some() {
                    self.read_local(&l, sp)
                } else {
                    l.reg()
                };
                let mut cur_ty = l.ty();
                for seg in &segs[1..] {
                    if !seg.generics.is_empty() {
                        self.ctx.err(sp, "type arguments are not valid on a field");
                        return Err(());
                    }
                    // the law: the chain never peels — `p.x` through
                    // a nullable demands the assert (`p!.x`)
                    self.demand_assert(cur_ty, sp)?;
                    let TyKind::Struct { fields } = self.ctx.types.kind(cur_ty).clone() else {
                        self.ctx.err(
                            sp,
                            format!(
                                "`{}` has no field `{}` — `{}` is not a record",
                                self.ctx.type_name(cur_ty),
                                self.ctx.spelling(seg.name),
                                self.ctx.type_name(cur_ty)
                            ),
                        );
                        return Err(());
                    };
                    let Some(fidx) = fields.iter().position(|f| f.name.id == seg.name.ident) else {
                        self.ctx.err(
                            sp,
                            format!(
                                "`{}` has no field `{}`",
                                self.ctx.type_name(cur_ty),
                                self.ctx.spelling(seg.name)
                            ),
                        );
                        return Err(());
                    };
                    // the member-visibility law rides each hop: a plain
                    // field is module-private
                    if let Some(msg) =
                        self.ctx
                            .field_vis_err(cur_ty, seg.name.ident, self.ctx.spelling(seg.name))
                    {
                        self.ctx.err(sp, msg);
                        return Err(());
                    }
                    let fty = fields[fidx].ty;
                    let dst = self.new_reg(fty);
                    self.emit(
                        Op::GetF {
                            dst,
                            obj: cur,
                            field: fidx as u32,
                            repr: self.ctx.types.repr_of(fty),
                        },
                        sp,
                    );
                    cur = dst;
                    cur_ty = fty;
                }
                return Ok(Some(cur_ty));
            }
        }
        Ok(None)
    }

    /// The enum-member rung: `Color::Red` as a value — a LOCAL enum's
    /// member list, an own-use enum behind the crossing predicate, or a
    /// used enum's carried descriptor row. `Ok(None)` — the name is not
    /// a variant (a member lane answers below); the caller's rungs carry
    /// on.
    fn read_enum_member_value(
        &mut self,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 2 {
            let base = segs[0].name.ident;
            let member = segs[1].name.ident;
            // a LOCAL enum (the decl's member list) or a USED enum (the
            // carried descriptor row — the member values ride it), with
            // the own-package import lane between: the name binds
            // through its target module, the crossing predicate gating
            let enum_hit: Option<(TypeId, Vec<(IdentId, i64)>)> =
                if let Some(e) = self.ctx.enum_here(base) {
                    Some((e.ty, e.members.iter().map(|m| (m.id, 0)).collect()))
                } else if let Some(target) = self.ctx.own_use_target(base) {
                    match self.ctx.enum_in(target, base) {
                        Some(e) => {
                            let from = self.ctx.cur_mod;
                            if !self.ctx.vis_crosses(from, target, e.vis) {
                                self.ctx.err(
                                    sp,
                                    format!(
                                        "`{}::{}` — {}",
                                        self.ctx.mods.key(target),
                                        self.ctx.spelling(segs[0].name),
                                        self.ctx.vis_hint(
                                            self.ctx.spelling(segs[0].name),
                                            from,
                                            target,
                                            e.vis
                                        )
                                    ),
                                );
                                return Err(());
                            }
                            Some((e.ty, e.members.iter().map(|m| (m.id, 0)).collect()))
                        }
                        None => None,
                    }
                } else {
                    // the per-file key IS the gate: only the files
                    // whose `use` bound the enum name resolve it
                    self.ctx.foreign_enum(base)
                };
            if let Some((ty, members)) = enum_hit {
                if let Some(i) = members.iter().position(|(m, _)| *m == member) {
                    if !segs[0].generics.is_empty() || !segs[1].generics.is_empty() {
                        self.ctx
                            .err(sp, "generic paths are not supported in this build");
                        return Err(());
                    }
                    let reg = self.new_reg(ty);
                    self.emit(
                        Op::EnumNew {
                            dst: reg,
                            ty,
                            member: i as u32,
                        },
                        sp,
                    );
                    return Ok(Some(ty));
                }
                // NOT a variant — the member lane answers below (`Color::red`)
            }
        }
        Ok(None)
    }

    /// The member-value lane: `T::m` is the member's function pointer
    /// (the receiver is its first parameter) — the one door's heads
    /// answered through a member projection. `Ok(None)` — the head is
    /// none of the lane's; the caller's rungs carry on.
    fn read_member_value(
        &mut self,
        segs: &[PathSeg],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 2 {
            let (head, member) = (&segs[0], &segs[1]);
            // law 4 — the head is available exactly where the call
            // lane's is: a bare type name resolves in the CURRENT
            // module, another module's type names its qualified spelling.
            if let Some(home) = self.ctx.type_home(head.name.ident) {
                if home != self.ctx.cur_mod {
                    let home_key = self.ctx.mods.key(home);
                    let q = home_key.replace('/', "::");
                    let prefix = if q.is_empty() {
                        String::new()
                    } else {
                        format!("{q}::")
                    };
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home_key}` ({}) — bind it with `use {q}::{{ {} }}` (or qualify: `{}{}::{}`)",
                            self.ctx.spelling(head.name),
                            self.ctx.mods.display(home),
                            self.ctx.spelling(head.name),
                            prefix,
                            self.ctx.spelling(head.name),
                            self.ctx.spelling(member.name),
                        ),
                    );
                    return Err(());
                }
            }
            if self.ctx.find_iface(head.name.ident).is_some() {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is an interface — its members are signatures; call one on a value (`x.{}(..)`)",
                        self.ctx.spelling(head.name),
                        self.ctx.spelling(member.name)
                    ),
                );
                return Err(());
            }
            // the lane answers the heads the one door resolves: local
            // data, local enum, builtin, and the used structs (a plain
            // struct binds the exporter's fn, a generic one mirrors).
            if matches!(
                self.resolve_static_head(head.name.ident),
                ResolvedHead::Data(..)
                    | ResolvedHead::Enum(..)
                    | ResolvedHead::Native
                    | ResolvedHead::ForeignData(_)
                    | ResolvedHead::ForeignGeneric(_)
            ) {
                let home = self.ctx.cur_mod;
                let proj = self.project_path(head, member, home, expected, sp)?;
                let fid = proj.mint(self.ctx, vec![]);
                return self.make_fn_value(fid, proj.ptys, proj.ret, sp).map(Some);
            }
        }
        Ok(None)
    }

    pub(crate) fn load_module_const(
        &mut self,
        init: InFile<ExprRef>,
        ty: TypeId,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<u16> {
        // the shape gate is the declare stage's (`pkg/declare/gates.rs` —
        // `Ctx::compile_module_consts`, the message the book quotes) —
        // this arm never fires on a program that reached codegen. A
        // float literal's exact bit-level negation
        // rides too (the exports fold's `const_lit_bits` law — `-inf`
        // and `-0.0` included; the sign flip, nothing computed).
        let lit = match init.value {
            ExprRef::Lit(lh) => lh.get(self.ctx.ast()).lit.clone(),
            ExprRef::Unary(h) => {
                let n = h.get(self.ctx.ast());
                if n.op != UnOp::Neg {
                    return Err(());
                }
                let ExprRef::Lit(lh) = n.expr else {
                    return Err(());
                };
                match lh.get(self.ctx.ast()).lit.clone() {
                    Lit::Float(b, sfx) => Lit::Float((-f64::from_bits(b)).to_bits(), sfx),
                    _ => return Err(()),
                }
            }
            _ => return Err(()),
        };
        match lit {
            Lit::Int(v, sfx) => {
                // the same default-width law as `load_lit` — module scope
                // gets no free pass
                if sfx.is_none() && v > i32::MAX as u64 {
                    self.ctx.err(sp, format!(
                        "integer literal {v} exceeds the `i32` default — add an explicit suffix like `u64`"
                    ));
                }
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits: v }, sp);
                Ok(reg)
            }
            Lit::Float(b, _) => {
                // same f32 narrowing as `load_lit`
                let bits = if ty == TY_F32 {
                    (f64::from_bits(b) as f32 as f64).to_bits()
                } else {
                    b
                };
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                Ok(reg)
            }
            Lit::Bool(v) => {
                let reg = self.new_reg(ty);
                self.emit(
                    Op::ConstRaw {
                        dst: reg,
                        bits: v as u64,
                    },
                    sp,
                );
                Ok(reg)
            }
            Lit::Str(s) => {
                let k = self.konst(ConstVal::Str(s));
                let reg = self.new_reg(TY_STR);
                self.emit(
                    Op::Const {
                        dst: reg,
                        k: k as u32,
                    },
                    sp,
                );
                Ok(reg)
            }
            // `RawStr`/`Nil` are rejected by the same check-layer gate
            Lit::RawStr(_) | Lit::Nil => Err(()),
        }
    }
}
