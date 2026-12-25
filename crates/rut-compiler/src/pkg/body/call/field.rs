//! Field reads and the union provenance/capability checks that guard them.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    pub(crate) fn compile_field(
        &mut self,
        recv: ExprRef,
        name: rut_ast::Name,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let nid = name.ident;
        // `<namespace>.CONST` died with the namespace mechanism — a
        // dep namespace's consts read `math::PI` (the qualified VALUE
        // path, `compile_qualified_value`)
        let rt = self.compile_expr(recv, None)?;
        let rreg = self.code.last_reg();
        // `p.x` never peels — the law: the receiver's assert is the
        // author's to spell (`p!.x`, ONE layer per `!`)
        self.demand_assert(rt, sp)?;
        // receiver silence (the quiet-audit law): a member read on the
        // poison row resolves NOTHING and diagnoses NOTHING — the
        // annotation failure already diagnosed, and `"<err>` has no
        // field ..." would read as a false error
        if self.types.is_err(rt) {
            return Err(());
        }
        // the check's placeholder world: a field read on a `#<param>`
        // value defers to the instantiating compile (its concrete type's
        // fields are known there)
        if self.placeholder_head(rt) {
            let dst = self.new_reg(rt);
            self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
            return Ok(rt);
        }
        if let TyKind::Struct { fields } = self.types.table().kind(rt).clone() {
            if let Some(fidx) = fields.iter().position(|f| f.name.id == nid) {
                // the member-visibility law: a plain field is
                // module-private — the read site's module must see the
                // declaring module through the dial
                if let Some(msg) = self.pkg_scope.field_vis_err(
                    self.module(),
                    self.types,
                    rt,
                    nid,
                    self.spelling(name),
                ) {
                    self.build.err(sp, msg);
                    return Err(());
                }
                let fty = fields[fidx].ty;
                let dst = self.new_reg(fty);
                self.emit(
                    Op::GetF {
                        dst,
                        obj: rreg,
                        field: fidx as u32,
                        repr: self.types.table().repr_of(fty),
                    },
                    sp,
                );
                return Ok(fty);
            }
            // a method spelled with `.` but never called — the law's hint.
            // The decl is found off the receiver's type (an instantiation
            // names its decl through `inst_data`; a concrete one matches
            // `datas` by its own `ty`).
            let dname = self
                .types
                .inst_data()
                .get(&rt)
                .map(|(n, _)| *n)
                .or_else(|| {
                    self.pkg_scope
                        .datas_of()
                        .iter()
                        .find(|(_, d)| d.ty == rt)
                        .map(|(n, _)| *n)
                });
            let is_a_member = dname
                .and_then(|n| self.pkg_scope.find_data(n))
                .is_some_and(|d| d.methods.iter().any(|(m, _)| m.id == nid))
                || self
                    .types
                    .find_foreign_method(self.pkg_scope, rt, nid)
                    .is_some();
            let msg = if is_a_member {
                format!(
                    "`{}` has no field `{}` — a method is a value at `{}::{}`, or call it (`x.{}(..)`)",
                    self.types.name(rt),
                    self.spelling(name),
                    self.types.name(rt),
                    self.spelling(name),
                    self.spelling(name)
                )
            } else {
                format!(
                    "`{}` has no field `{}`",
                    self.types.name(rt),
                    self.spelling(name)
                )
            };
            self.build.err(sp, msg);
            return Err(());
        }
        if matches!(self.types.table().kind(rt), TyKind::IfaceObj { .. }) {
            self.build.err(sp, "interface objects have no fields — `d.x` on an interface-typed value is a compile error");
            return Err(());
        }
        self.build.err(
            sp,
            format!(
                "`{}` has no field `{}`",
                self.types.name(rt),
                self.spelling(name)
            ),
        );
        Err(())
    }

    /// The (generic, bound node) when a receiver expression's static type
    /// is spelled from a union-bounded generic of this frame:
    /// a bare path bound from one (param, annotated let, a copy of
    /// either), or a direct data field whose declared type node spells
    /// the generic (`self.k` in a struct body). Pure AST + declared-shape
    /// question — the receiver does not need compiling twice.
    pub(crate) fn union_provenance(&mut self, recv: ExprRef) -> Option<(IdentId, InFile<TyRef>)> {
        match recv {
            ExprRef::Path(ph) if ph.get(self.ast()).segs.len() == 1 => {
                let g = self.env.union_sym(ph.get(self.ast()).segs[0].name.ident)?;
                self.env.union_bound(g).map(|b| (g, b))
            }
            ExprRef::Field(fh) => {
                let (base, name) = {
                    let n = fh.get(self.ast());
                    (n.recv, n.name.ident)
                };
                // the chain head: a single-seg path — or the receiver
                // itself (`self.k`: the `Self_` node, bound as `self`)
                let head = match base {
                    ExprRef::Path(ph) => {
                        let segs = &ph.get(self.ast()).segs;
                        if segs.len() != 1 || !segs[0].generics.is_empty() {
                            return None;
                        }
                        segs[0].name.ident
                    }
                    ExprRef::Self_(h) if !h.get(self.ast()).is_ty => sym::SELF,
                    _ => return None,
                };
                let base_ty = self.fn_scope.lookup(head)?.ty();
                let field_ty_node = self.declared_field_ty_node(base_ty, name)?;
                match field_ty_node {
                    TyRef::Path(th)
                        if th.get(self.ast()).segs.len() == 1
                            && th.get(self.ast()).segs[0].generics.is_empty() =>
                    {
                        let g = th.get(self.ast()).segs[0].name.ident;
                        self.env.union_bound(g).map(|b| (g, b))
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The declared type NODE of field `name` on a data value of `ty` —
    /// the instantiation's substitute types are concrete, but the
    /// capability gate spells the GENERIC through the original decl.
    fn declared_field_ty_node(&self, base_ty: TypeId, name: IdentId) -> Option<TyRef> {
        let decl_node: InFile<ItemRef> = match self.types.inst_data().get(&base_ty).cloned() {
            Some((dname, _)) => self.pkg_scope.find_data(dname)?.node,
            None => {
                self.pkg_scope
                    .datas_of()
                    .iter()
                    .find(|(_, d)| d.ty == base_ty)?
                    .1
                    .node
            }
        };
        // the field decls are the TYPE's file's nodes — read through
        // that file's tree, wherever this walk's scope points
        let decl_ast = self.pkg_scope.files().ast(decl_node.file);
        let fields = match decl_node.value {
            ItemRef::Struct(h) => h.get(decl_ast).fields.clone(),
            _ => return None,
        };
        fields.iter().find_map(|&f| {
            let FieldRef::Field(fh) = f else {
                return None;
            };
            let fd = fh.get(decl_ast);
            (fd.name.ident == name).then_some(fd.ty)
        })
    }

    /// The capability gate itself:
    /// a call `recv.name(..)` where the receiver is spelled from a
    /// union-bounded generic requires EVERY member of the bound to
    /// provide `name`. The union admits all its members at once, so a
    /// body written against `K` must typecheck for each — diagnosing now
    /// (naming the offending member and the bound) where per-instantiation
    /// implicit checking would only surface it if that member were ever
    /// actually instantiated. Dispatch is unaffected: the concrete member
    /// still binds its own impl below.
    pub(crate) fn check_union_capability(
        &mut self,
        recv: ExprRef,
        name: rut_ast::Name,
        sp: ModuleFileSpan,
    ) {
        let nid = name.ident;
        let Some((g, bnode)) = self.union_provenance(recv) else {
            return;
        };
        let members = self.types.resolve_bound_members(
            self.pkg_scope,
            self.build,
            self.names,
            self.emit,
            bnode,
            self.env.subst(),
        );
        for m in members {
            let crate::pkg::resolve::BoundMember::Concrete(c) = m else {
                continue;
            };
            if !self.types.member_has_method(self.pkg_scope, c, nid) {
                let ty = self.types.name(c).to_string();
                let union =
                    crate::pkg::resolve::bound_ty_str(self.pkg_scope, bnode.file, bnode.value);
                let gtext = self
                    .env
                    .subst()
                    .iter()
                    .find(|(n, _)| n.id == g)
                    .map(|(n, _)| n.text.to_string())
                    .unwrap_or_default();
                self.build.err(sp, format!(
                    "`{ty}` does not provide `{}` — `{}` requires `{union}` and a call on `{}` needs every member of the union to provide it",
                    self.spelling(name), gtext, gtext
                ));
                return;
            }
        }
    }
}
