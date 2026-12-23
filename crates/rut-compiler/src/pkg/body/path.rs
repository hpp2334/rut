//! A path read as a value: the bare name, the field chain, the enum member, and the member-value lane — plus module-const loads.

use super::*;
use crate::pkg::body::call::ResolvedHead;
use crate::pkg::scope::Binding;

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
        if self.pkg_scope.used_pkg_head(segs[0].name.ident) {
            self.package_head_error(&segs, segs[segs.len() - 1].name, sp);
            return Err(());
        }
        if self.fn_scope.is_poisoned(segs[0].name.ident) {
            return Err(()); // the failed `let` is already diagnosed
        }
        self.build.err(
            sp,
            format!(
                "unknown name `{}`",
                segs.iter()
                    .map(|s| self.spelling(s.name).to_string())
                    .collect::<Vec<_>>()
                    .join("::")
            ),
        );
        Err(())
    }

    /// The single-name rung: the chain's one question. Level 0 — the
    /// body's locals — stays `FnScope`'s; levels 1–4 are
    /// [`PkgScope::lookup`]'s, dispatched on the `Binding`: the consts
    /// load, the fns mint their value, the terminal miss carries
    /// [`PkgScope::miss_hint`]'s hints. `Ok(None)` — the path is not a
    /// bare name; the caller's rungs carry on.
    fn read_single_name(
        &mut self,
        segs: &[PathSeg],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 1 && segs[0].generics.is_empty() {
            let src_name = segs[0].name;
            let name = src_name.ident;
            if let Some(l) = self.fn_scope.lookup(name).cloned() {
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
            if name == sym::PANIC
                && self
                    .pkg_scope
                    .find_foreign_fn(self.module(), name)
                    .is_some_and(|ef| ef.is_intrinsic)
            {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is a function — call it: `{}(..)`",
                        self.spelling(src_name),
                        self.spelling(src_name)
                    ),
                );
                return Err(());
            }
            // levels 1–4 — one question, the precedence in the levels
            let binding = self.pkg_scope.lookup(self.module(), name);
            match binding {
                // a `const` — an own-use binding (level 1), the module's
                // own (level 2): the crossing predicate gates, the
                // load-time lane loads. The const's annotation and
                // initializer are the DECLARING file's nodes — resolve
                // and load under that file's scope (the declaration's
                // own scope)
                Some(Binding::Const(home, (_, ty_node, init, lvis))) => {
                    let from = self.module();
                    if !self.pkg_scope.vis_crosses(from, home, lvis) {
                        self.build.err(
                            sp,
                            format!(
                                "`{}::{}` — {}",
                                self.pkg_scope.modules().key(home),
                                self.spelling(src_name),
                                self.pkg_scope
                                    .vis_hint(self.spelling(src_name), from, home, lvis)
                            ),
                        );
                        return Err(());
                    }
                    // the const's annotation and initializer are the
                    // DECLARING file's nodes — the window names that file
                    let ty = self.in_module(init.file, |this| {
                        let ty = ty_node
                            .map(|t| this.resolve_type_now(t.value))
                            .unwrap_or(TY_I32);
                        let _reg = this.load_module_const(init, ty, expected, sp)?;
                        Ok(ty)
                    })?;
                    return Ok(Some(ty));
                }
                // a used constant (native modules: `calc::PI`)
                Some(Binding::ConstVal(ty, bits)) => {
                    let reg = self.new_reg(ty);
                    self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                    return Ok(Some(ty));
                }
                // a fn name in VALUE position: the fn's own value — the
                // own node mints here (a fn of ANOTHER module — the use
                // target's — crosses through the dial), a used row
                // through its lane
                Some(Binding::Fn(node)) => {
                    let from = self.module();
                    let vis = node.get(self.pkg_scope.files()).vis();
                    if !self.pkg_scope.vis_crosses(from, node.file, vis) {
                        self.build.err(
                            sp,
                            format!(
                                "`{}::{}` — {}",
                                self.pkg_scope.modules().key(node.file),
                                self.pkg_scope.fn_text(name),
                                self.pkg_scope.vis_hint(
                                    &self.pkg_scope.fn_text(name),
                                    from,
                                    node.file,
                                    vis
                                )
                            ),
                        );
                        return Err(());
                    }
                    return Ok(Some(self.fn_value_of_node(name, node, sp)?));
                }
                Some(Binding::ForeignFn(ef)) => {
                    return Ok(Some(self.foreign_fn_value(&ef, sp)?));
                }
                // a type, a module, an interface — no value; the miss
                // ladder names the fix
                _ => {}
            }
            if self.fn_scope.is_poisoned(name) {
                return Err(()); // the failed `let` is already diagnosed
            }
            // a used GENERIC fn has no monomorphic value — diagnose at
            // the use site instead of the fallthrough's unknown-name
            if self
                .pkg_scope
                .find_foreign_generic_fn(self.module(), name)
                .is_some()
            {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is generic — call it; generic fns have no value without type arguments",
                        self.pkg_scope.fn_text(name)
                    ),
                );
                return Err(());
            }
            // the terminal miss carries the binding hints, spelled once
            let msg = self
                .pkg_scope
                .miss_hint(self.module(), src_name)
                .unwrap_or_else(|| format!("unknown name `{}`", self.spelling(src_name)));
            self.build.err(sp, msg);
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
            if let Some(l) = self.fn_scope.lookup(segs[0].name.ident).cloned() {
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
                        self.build
                            .err(sp, "type arguments are not valid on a field");
                        return Err(());
                    }
                    // the law: the chain never peels — `p.x` through
                    // a nullable demands the assert (`p!.x`)
                    self.demand_assert(cur_ty, sp)?;
                    // the check's placeholder world: a field chain on a
                    // `#<param>` value defers to the instantiating
                    // compile
                    if self.placeholder_head(cur_ty) {
                        let dst = self.new_reg(cur_ty);
                        self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
                        return Ok(Some(cur_ty));
                    }
                    let TyKind::Struct { fields } = self.types.table().kind(cur_ty).clone() else {
                        self.build.err(
                            sp,
                            format!(
                                "`{}` has no field `{}` — `{}` is not a record",
                                self.types.name(cur_ty),
                                self.spelling(seg.name),
                                self.types.name(cur_ty)
                            ),
                        );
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
                    // the member-visibility law rides each hop: a plain
                    // field is module-private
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
                if let Some(e) = self.pkg_scope.enum_in(self.module(), base) {
                    Some((e.ty, e.members.iter().map(|m| (m.id, 0)).collect()))
                } else if let Some(target) = self.pkg_scope.own_use_target(self.module(), base) {
                    match self.pkg_scope.enum_in(target, base) {
                        Some(e) => {
                            let from = self.module();
                            if !self.pkg_scope.vis_crosses(from, target, e.vis) {
                                self.build.err(
                                    sp,
                                    format!(
                                        "`{}::{}` — {}",
                                        self.pkg_scope.modules().key(target),
                                        self.spelling(segs[0].name),
                                        self.pkg_scope.vis_hint(
                                            self.spelling(segs[0].name),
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
                    self.pkg_scope.find_foreign_enum(self.module(), base)
                };
            if let Some((ty, members)) = enum_hit {
                if let Some(i) = members.iter().position(|(m, _)| *m == member) {
                    if !segs[0].generics.is_empty() || !segs[1].generics.is_empty() {
                        self.build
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
            if let Some(home) = self.pkg_scope.type_home(head.name.ident) {
                if home != self.module() {
                    let home_key = self.pkg_scope.modules().key(home);
                    let q = home_key.replace('/', "::");
                    let prefix = if q.is_empty() {
                        String::new()
                    } else {
                        format!("{q}::")
                    };
                    self.build.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home_key}` ({}) — bind it with `use {q}::{{ {} }}` (or qualify: `{}{}::{}`)",
                            self.spelling(head.name),
                            self.pkg_scope.modules().display(home),
                            self.spelling(head.name),
                            prefix,
                            self.spelling(head.name),
                            self.spelling(member.name),
                        ),
                    );
                    return Err(());
                }
            }
            if self.pkg_scope.find_iface(head.name.ident).is_some() {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is an interface — its members are signatures; call one on a value (`x.{}(..)`)",
                        self.spelling(head.name),
                        self.spelling(member.name)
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
                let home = self.module();
                let proj = self.project_path(head, member, home, expected, sp)?;
                let fid = proj.mint(
                    self.pkg_scope,
                    self.module(),
                    self.types,
                    self.build,
                    self.names,
                    self.emit,
                    vec![],
                );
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
        // `compile_module_consts`, the message the book quotes) —
        // this arm never fires on a program that reached codegen. A
        // float literal's exact bit-level negation
        // rides too (the exports fold's `const_lit_bits` law — `-inf`
        // and `-0.0` included; the sign flip, nothing computed).
        let lit = match init.value {
            ExprRef::Lit(lh) => lh.get(self.ast()).lit.clone(),
            ExprRef::Unary(h) => {
                let n = h.get(self.ast());
                if n.op != UnOp::Neg {
                    return Err(());
                }
                let ExprRef::Lit(lh) = n.expr else {
                    return Err(());
                };
                match lh.get(self.ast()).lit.clone() {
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
                    self.build.err(sp, format!(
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
