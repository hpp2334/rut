//! Field reads and the union provenance/capability checks that guard them.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_field(
        &mut self,
        recv: ExprRef,
        name: rut_ast::Name,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_field_inner(recv, name, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let recv_node = ch[0];
        let recv_key = self.recorder.node_ty(recv_node);
        let recv_ty = self.compile.types.lookup_key(&recv_key).unwrap_or(TY_ERR);
        let ir_name = self.ir_name(name);
        let (index, field_key, node_key) = if self.placeholder_head(recv_ty) {
            let member_key = crate::keyed::TypeKey::Member {
                receiver: Box::new(recv_key.clone()),
                name: ir_name.clone(),
                access: crate::keyed::MemberAccess::Field,
            };
            (None, member_key.clone(), member_key)
        } else if let TyKind::Struct { fields } = self.compile.types.table().kind(recv_ty).clone() {
            let pos = fields.iter().position(|f| f.name.id == name.ident);
            if let Some(i) = pos {
                (
                    Some(i as u32),
                    self.compile.types.key_of(fields[i].ty),
                    self.compile.types.key_of(ty),
                )
            } else {
                (
                    None,
                    self.compile.types.key_of(ty),
                    self.compile.types.key_of(ty),
                )
            }
        } else {
            (
                None,
                self.compile.types.key_of(ty),
                self.compile.types.key_of(ty),
            )
        };
        self.recorder.node(
            crate::typed::Kind::Field {
                recv: recv_node,
                recv_ty: recv_key,
                name: ir_name,
                index,
                field_ty: field_key,
            },
            node_key,
            m,
            sp,
        );
        Ok(ty)
    }

    fn compile_field_inner(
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
        // `p.x` never peels — the law: the receiver's assert is the
        // author's to spell (`p!.x`, ONE layer per `!`)
        self.demand_assert(rt, sp)?;
        // receiver silence (the quiet-audit law): a member read on the
        // poison row resolves NOTHING and diagnoses NOTHING — the
        // annotation failure already diagnosed, and `"<err>` has no
        // field ..." would read as a false error
        if self.compile.types.is_err(rt) {
            return Err(());
        }
        // the check's placeholder world: a field read on a `#<param>`
        // value defers to the instantiating compile (its concrete type's
        // fields are known there)
        if self.placeholder_head(rt) {
            return Ok(rt);
        }
        if let TyKind::Struct { fields } = self.compile.types.table().kind(rt).clone() {
            if let Some(fidx) = fields.iter().position(|f| f.name.id == nid) {
                // the member-visibility law: a plain field is
                // module-private — the read site's module must see the
                // declaring module through the dial
                if let Some(msg) =
                    self.compile
                        .field_vis_err(self.module(), rt, nid, self.spelling(name))
                {
                    self.compile.build.err(sp, msg);
                    return Err(());
                }
                let fty = fields[fidx].ty;
                return Ok(fty);
            }
            // a method spelled with `.` but never called — the law's hint.
            // The decl is found off the receiver's type (an instantiation
            // names its decl through `inst_data`; a concrete one matches
            // `datas` by its own `ty`).
            let dname = self
                .compile
                .types
                .inst_data()
                .get(&rt)
                .map(|(n, _)| *n)
                .or_else(|| {
                    self.compile
                        .build
                        .decls()
                        .iter()
                        .find(|d| {
                            matches!(&d.kind, crate::keyed::DeclSpec::Struct { .. })
                                && self.compile.types.decl_ty(d) == rt
                        })
                        .map(|d| d.name.id)
                });
            let is_a_member = dname
                .and_then(|n| self.compile.build.find_data(&self.compile.scope, n))
                .is_some_and(|d| match &d.kind {
                    crate::keyed::DeclSpec::Struct { methods, .. } => methods.iter().any(|mk| {
                        self.compile
                            .build
                            .decl(mk)
                            .is_some_and(|m| m.name.id == nid)
                    }),
                    _ => false,
                })
                || self
                    .compile
                    .types
                    .find_foreign_method(&self.compile.scope, rt, nid)
                    .is_some();
            let msg = if is_a_member {
                let ty_label = self.ty_name(rt);
                format!(
                    "`{}` has no field `{}` — a method is a value at `{}::{}`, or call it (`x.{}(..)`)",
                    ty_label,
                    self.spelling(name),
                    value_path_label(&ty_label),
                    self.spelling(name),
                    self.spelling(name)
                )
            } else {
                format!(
                    "`{}` has no field `{}`",
                    self.ty_name(rt),
                    self.spelling(name)
                )
            };
            self.compile.build.err(sp, msg);
            return Err(());
        }
        if matches!(self.compile.types.table().kind(rt), TyKind::IfaceObj { .. }) {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is an interface object — it has no fields; call a member on a value",
                    self.ty_name(rt)
                ),
            );
            return Err(());
        }
        self.compile.build.err(
            sp,
            format!(
                "`{}` has no field `{}`",
                self.ty_name(rt),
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
                let base_ty = self.fn_scope.lookup(head)?.1.ty();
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
        let entry = match self.compile.types.inst_data().get(&base_ty).cloned() {
            Some((dname, _)) => self.compile.build.find_data(&self.compile.scope, dname)?,
            None => self.compile.build.decls().iter().find(|d| {
                matches!(&d.kind, crate::keyed::DeclSpec::Struct { .. })
                    && self.compile.types.decl_ty(d) == base_ty
            })?,
        };
        let any = rut_ast::AnyHandle {
            kind: entry.key.node.kind,
            idx: entry.key.node.idx,
        };
        let decl_ast = self.compile.scope.files().ast(entry.key.module);
        let fields = any
            .downcast::<rut_ast::StructNode>()?
            .get(decl_ast)
            .fields
            .clone();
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
        let members = self.compile.resolve_bound_members(bnode, self.env.subst());
        for m in members {
            let crate::pkg::resolve::BoundMember::Concrete(c) = m else {
                continue;
            };
            if !self.compile.member_has_method(c, nid) {
                let ty = self.ty_name(c).to_string();
                let union =
                    crate::pkg::resolve::bound_ty_str(&self.compile.scope, bnode.file, bnode.value);
                let gtext = self
                    .env
                    .subst()
                    .iter()
                    .find(|(n, _)| n.id == g)
                    .map(|(n, _)| n.text.to_string())
                    .unwrap_or_default();
                self.compile.build.err(sp, format!(
                    "`{ty}` does not provide `{}` — `{}` requires `{union}` and a call on `{}` needs every member of the union to provide it",
                    self.spelling(name), gtext, gtext
                ));
                return;
            }
        }
    }
}

/// A receiver type label shown as a value-path example: generic arguments on
/// a value path ride the turbofish (`Holder::<i32>`); a plain label is
/// unchanged.
fn value_path_label(label: &str) -> String {
    match label.find('<') {
        Some(at) => format!("{}::{}", &label[..at], &label[at..]),
        None => label.to_string(),
    }
}
