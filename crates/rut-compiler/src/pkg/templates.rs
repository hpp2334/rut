//! The template closure and specialization (Phase 5 Part B).
//!
//! A template is a generic body's typed IR, typechecked once in its
//! owner against `#<param>` placeholder rows. A consumer (or its own
//! package) specializes it: substitute the exact `GenericParamKey`
//! leaves, place the concrete keys in the local table, and lower it into
//! a local body slot.

use crate::pkg::Compile;
use std::collections::{HashSet, VecDeque};

use crate::vocab::types::{
    FieldInfo, FieldVis, PrimTy, TyKind, TypeId, TY_BOOL, TY_F32, TY_I32, TY_NIL, TY_STR,
};
use crate::vocab::Name;
use rut_ast::sym;
use rut_ast::{AnyHandle, FieldDeclNode, FnNode, Handle, MethodDeclNode, NodeKindId};

use crate::filed::InFile;
use crate::keyed::{
    BodyKey, BoundRow, BoundTarget, DeclEntry, DeclSpec, FieldRow, GenericParamKey, IfaceKey,
    LocalBody, NodeKey, PlaceError, Specialization, Template, TypeKey,
};
use crate::pkg::lower::FuncShape;
use crate::pkg::state::{BodyNode, BodySpec, TcResult};
use crate::session::files::ModuleFileSpan;
use crate::typed::{ChildIr, Kind, PathPlan, TypedIr};

fn any_handle(key: &NodeKey) -> AnyHandle {
    AnyHandle {
        kind: key.node.kind,
        idx: key.node.idx,
    }
}

fn pkg_filed(key: &NodeKey) -> crate::filed::PkgFiled<AnyHandle> {
    crate::filed::PkgFiled {
        pkg: key.pkg.clone(),
        at: InFile::new(key.module, any_handle(key)),
    }
}

fn assign_target_key(target: &crate::typed::AssignTarget) -> Option<&TypeKey> {
    use crate::typed::AssignTarget::*;
    match target {
        Local { ty, .. } | Field { ty, .. } => Some(ty),
        Chain { last, .. } => Some(&last.ty),
        IndexMap { val, .. } => Some(val),
        IndexSeq { elem, .. } => Some(elem),
        Defer => None,
    }
}

fn generic_param_keys(owner: &NodeKey, generics: &[crate::vocab::Name]) -> Vec<GenericParamKey> {
    generics
        .iter()
        .map(|g| GenericParamKey {
            owner: owner.clone(),
            param: g.clone(),
        })
        .collect()
}

fn entry_generics(entry: &DeclEntry) -> Vec<crate::vocab::Name> {
    match &entry.kind {
        DeclSpec::Struct { generics, .. }
        | DeclSpec::Enum { generics, .. }
        | DeclSpec::Interface { generics, .. }
        | DeclSpec::Function { generics, .. }
        | DeclSpec::Method { generics, .. } => generics.clone(),
        _ => Vec::new(),
    }
}

fn is_generic_target(entry: &DeclEntry) -> bool {
    match &entry.kind {
        DeclSpec::Function { generics, .. } => !generics.is_empty(),
        DeclSpec::Method {
            owner, generics, ..
        } => {
            if !generics.is_empty() {
                return true;
            }
            // the owner struct's generics are only in its own entry;
            // the caller checks that through `is_generic_method`.
            let _ = owner;
            false
        }
        _ => false,
    }
}

fn scan_ir(ir: &TypedIr, keys: &mut Vec<TypeKey>, refs: &mut Vec<NodeKey>) {
    keys.push(ir.ret.clone());
    for p in &ir.params {
        keys.push(p.ty.clone());
    }
    for b in &ir.bindings {
        keys.push(b.ty.clone());
    }
    for n in &ir.nodes {
        keys.push(n.ty.clone());
        if let Some(e) = &n.expected {
            keys.push(e.clone());
        }
        scan_kind(&n.kind, keys, refs);
    }
}

fn scan_kind(kind: &Kind, keys: &mut Vec<TypeKey>, refs: &mut Vec<NodeKey>) {
    use Kind::*;
    match kind {
        Path { plan } | SelfExpr { plan, .. } => match plan {
            PathPlan::ConstBits { ty, .. } | PathPlan::ConstStr { ty, .. } => keys.push(ty.clone()),
            PathPlan::EnumNew { ty, .. } => keys.push(ty.clone()),
            PathPlan::FieldChain { hops, .. } => {
                for h in hops {
                    keys.push(h.ty.clone());
                }
            }
            PathPlan::FnValue {
                key: BodyKey::Node { node, type_args },
            } => {
                refs.push(node.clone());
                keys.extend(type_args.iter().cloned());
            }
            _ => {}
        },
        Call { call } | Method { call, .. } => {
            keys.extend(call.facts.type_args.iter().cloned());
            match &call.target {
                crate::keyed::CallTarget::Free { decl, type_args } => {
                    refs.push(decl.clone());
                    keys.extend(type_args.iter().cloned());
                }
                crate::keyed::CallTarget::Method(mk) => {
                    refs.push(mk.member.clone());
                    keys.push(mk.receiver.clone());
                    keys.extend(mk.type_args.iter().cloned());
                    keys.extend(mk.sig.params.iter().cloned());
                    keys.push(mk.sig.ret.clone());
                }
                crate::keyed::CallTarget::Host {
                    decl, type_args, ..
                } => {
                    refs.push(decl.clone());
                    keys.extend(type_args.iter().cloned());
                }
                crate::keyed::CallTarget::Interface { iface, .. } => {
                    let crate::keyed::IfaceKey::Decl { type_args, .. } = iface;
                    keys.extend(type_args.iter().cloned());
                }
                crate::keyed::CallTarget::Open {
                    receiver,
                    method_type_args,
                    ..
                } => {
                    keys.push(receiver.clone());
                    keys.extend(method_type_args.iter().cloned());
                }
                crate::keyed::CallTarget::FnValue { fn_ty, .. } => keys.push(fn_ty.clone()),
                _ => {}
            }
        }
        Field {
            recv_ty, field_ty, ..
        } => {
            keys.push(recv_ty.clone());
            keys.push(field_ty.clone());
        }
        Index { recv_ty, elem, .. } => {
            keys.push(recv_ty.clone());
            keys.push(elem.clone());
        }
        Assert { inner_ty, .. } => keys.push(inner_ty.clone()),
        Assign { target, .. } => match target {
            crate::typed::AssignTarget::Local { ty, .. } => keys.push(ty.clone()),
            crate::typed::AssignTarget::Chain { hops, last, .. } => {
                keys.extend(hops.iter().map(|h| h.ty.clone()));
                keys.push(last.ty.clone());
            }
            crate::typed::AssignTarget::Field { ty, .. } => keys.push(ty.clone()),
            crate::typed::AssignTarget::IndexMap { key, val, .. } => {
                keys.push(key.clone());
                keys.push(val.clone());
            }
            crate::typed::AssignTarget::IndexSeq { elem, .. } => keys.push(elem.clone()),
            crate::typed::AssignTarget::Defer => {}
        },
        Lambda { child } | AsyncBlock { child } => scan_child(child, keys, refs),
        Record { sty, fields, .. } => {
            keys.push(sty.clone());
            for f in fields {
                keys.push(f.ty.clone());
                if let Some(init) = &f.init {
                    refs.push(init.field.clone());
                    keys.extend(init.type_args.iter().cloned());
                }
            }
        }
        ArrayLit { elem, .. } | ArrayRepeat { elem, .. } => keys.push(elem.clone()),
        WhenExpr {
            result_ty, arms, ..
        }
        | When {
            result_ty, arms, ..
        } => {
            if let Some(t) = result_ty {
                keys.push(t.clone());
            }
            for a in arms {
                for p in &a.pats {
                    match p {
                        crate::typed::PatternPlan::Lit { ty, scrut_ty, .. } => {
                            keys.push(ty.clone());
                            keys.push(scrut_ty.clone());
                        }
                        crate::typed::PatternPlan::Enum { enum_ty, .. } => {
                            keys.push(enum_ty.clone())
                        }
                        _ => {}
                    }
                }
            }
        }
        ForOf { loop_bindings, .. } => {
            keys.extend(loop_bindings.iter().map(|(_, t)| t.clone()));
        }
        ForC { binding, .. } => keys.push(binding.1.clone()),
        Await { elem, .. } => keys.push(elem.clone()),
        Typeid { ty } => keys.push(ty.clone()),
        Cast { from, to, .. } => {
            keys.push(from.clone());
            keys.push(to.clone());
        }
        Let { ty, bindings, .. } => {
            keys.push(ty.clone());
            keys.extend(bindings.iter().map(|(_, t)| t.clone()));
        }
        _ => {}
    }
}

fn scan_child(child: &ChildIr, keys: &mut Vec<TypeKey>, refs: &mut Vec<NodeKey>) {
    scan_ir(&child.ir, keys, refs);
}

fn collect_bound_keys(bound: &BoundTarget, keys: &mut Vec<TypeKey>) {
    match bound {
        BoundTarget::Iface(ik) => keys.push(TypeKey::IfaceObj(ik.clone())),
        BoundTarget::Type(k) => keys.push(k.clone()),
        BoundTarget::Union(ks) => keys.extend(ks.iter().cloned()),
    }
}

fn collect_decl_entry_keys(kind: &DeclSpec, keys: &mut Vec<TypeKey>) {
    match kind {
        DeclSpec::Function {
            params,
            ret,
            requires,
            ..
        } => {
            keys.extend(params.iter().cloned());
            keys.push(ret.clone());
            for r in requires {
                collect_bound_keys(&r.bound, keys);
            }
        }
        DeclSpec::Struct {
            fields,
            impls,
            crossable_impls,
            requires,
            ..
        } => {
            for f in fields {
                keys.push(f.ty.clone());
            }
            for i in impls.iter().chain(crossable_impls) {
                keys.push(TypeKey::IfaceObj(i.clone()));
            }
            for r in requires {
                collect_bound_keys(&r.bound, keys);
            }
        }
        DeclSpec::Interface { args, .. } => keys.extend(args.iter().cloned()),
        DeclSpec::Method {
            params,
            ret,
            requires,
            ..
        } => {
            keys.extend(params.iter().cloned());
            keys.push(ret.clone());
            for r in requires {
                collect_bound_keys(&r.bound, keys);
            }
        }
        DeclSpec::Const { ty, value: _ } => {
            keys.push(ty.clone());
        }
        DeclSpec::Alias { target } => match target {
            crate::keyed::AliasTarget::Type(k) => keys.push(k.clone()),
            crate::keyed::AliasTarget::Union(ks) => keys.extend(ks.iter().cloned()),
        },
        DeclSpec::Enum { .. } => {}
    }
}

fn collect_nested_decl_keys(key: &TypeKey, out: &mut Vec<NodeKey>) {
    match key {
        TypeKey::Decl { decl, type_args } => {
            if !out.contains(decl) {
                out.push(decl.clone());
            }
            for a in type_args {
                collect_nested_decl_keys(a, out);
            }
        }
        TypeKey::Array(e) | TypeKey::Opt(e) | TypeKey::Future(e) => {
            collect_nested_decl_keys(e, out)
        }
        TypeKey::Map(k, v) => {
            collect_nested_decl_keys(k, out);
            collect_nested_decl_keys(v, out);
        }
        TypeKey::Tuple(ts) => {
            for t in ts {
                collect_nested_decl_keys(t, out);
            }
        }
        TypeKey::Fn { params, ret } => {
            for p in params {
                collect_nested_decl_keys(p, out);
            }
            collect_nested_decl_keys(ret, out);
        }
        TypeKey::IfaceObj(ik) => {
            let IfaceKey::Decl { decl, type_args } = ik;
            if !out.contains(decl) {
                out.push(decl.clone());
            }
            for a in type_args {
                collect_nested_decl_keys(a, out);
            }
        }
        TypeKey::Derived {
            source,
            iface,
            concrete,
        } => {
            collect_nested_decl_keys(source, out);
            let IfaceKey::Decl { decl, .. } = iface;
            if !out.contains(decl) {
                out.push(decl.clone());
            }
            collect_nested_decl_keys(concrete, out);
        }
        TypeKey::Member {
            receiver, access, ..
        } => {
            collect_nested_decl_keys(receiver, out);
            if let crate::keyed::MemberAccess::Method { type_args } = access {
                for a in type_args {
                    collect_nested_decl_keys(a, out);
                }
            }
        }
        TypeKey::Fixed(_) | TypeKey::GenericParam(_) | TypeKey::CaptureCell { .. } => {}
    }
}

#[derive(Clone)]
pub(crate) struct Substitution<'a> {
    owner: &'a NodeKey,
    params: &'a [Name],
    args: &'a [TypeKey],
    extra: Vec<(NodeKey, Vec<Name>, Vec<TypeKey>)>,
}

impl<'a> Substitution<'a> {
    pub(crate) fn new(
        owner: &'a NodeKey,
        params: &'a [Name],
        args: &'a [TypeKey],
    ) -> Substitution<'a> {
        Substitution {
            owner,
            params,
            args,
            extra: Vec::new(),
        }
    }
    pub(crate) fn extend(&mut self, owner: &NodeKey, params: &[Name], args: &[TypeKey]) {
        self.extra
            .push((owner.clone(), params.to_vec(), args.to_vec()));
    }
    fn lookup(&self, owner: &NodeKey, param: &Name) -> Option<TypeKey> {
        if param.id == rut_ast::sym::SELF_TY && owner == self.owner {
            return Some(TypeKey::Decl {
                decl: owner.clone(),
                type_args: self.args.to_vec(),
            });
        }
        let find = |o: &NodeKey, ps: &[Name], args: &[TypeKey]| {
            ps.iter()
                .position(|p| p.id == param.id)
                .and_then(|i| args.get(i).cloned())
                .filter(|_| o == owner)
        };
        if let Some(k) = find(self.owner, self.params, self.args) {
            return Some(k);
        }
        for (o, ps, args) in &self.extra {
            if let Some(k) = find(o, ps, args) {
                return Some(k);
            }
        }
        None
    }
    pub(crate) fn key(&self, key: &TypeKey) -> TypeKey {
        match key {
            TypeKey::GenericParam(g) => self
                .lookup(&g.owner, &g.param)
                .unwrap_or_else(|| key.clone()),
            TypeKey::Decl { decl, type_args } => TypeKey::Decl {
                decl: decl.clone(),
                type_args: type_args.iter().map(|k| self.key(k)).collect(),
            },
            TypeKey::Array(e) => TypeKey::Array(Box::new(self.key(e))),
            TypeKey::Opt(e) => TypeKey::Opt(Box::new(self.key(e))),
            TypeKey::Map(k, v) => TypeKey::Map(Box::new(self.key(k)), Box::new(self.key(v))),
            TypeKey::Tuple(ts) => TypeKey::Tuple(ts.iter().map(|k| self.key(k)).collect()),
            TypeKey::Fn { params, ret } => TypeKey::Fn {
                params: params.iter().map(|k| self.key(k)).collect(),
                ret: Box::new(self.key(ret)),
            },
            TypeKey::Future(e) => TypeKey::Future(Box::new(self.key(e))),
            TypeKey::IfaceObj(i) => TypeKey::IfaceObj(IfaceKey::Decl {
                decl: match i {
                    IfaceKey::Decl { decl, .. } => decl.clone(),
                },
                type_args: match i {
                    IfaceKey::Decl { type_args, .. } => {
                        type_args.iter().map(|k| self.key(k)).collect()
                    }
                },
            }),
            TypeKey::Fixed(_)
            | TypeKey::CaptureCell { .. }
            | TypeKey::Derived { .. }
            | TypeKey::Member { .. } => key.clone(),
        }
    }
    pub(crate) fn bound(&self, b: &BoundRow) -> BoundRow {
        let bound = match &b.bound {
            BoundTarget::Iface(i) => BoundTarget::Iface(IfaceKey::Decl {
                decl: match i {
                    IfaceKey::Decl { decl, .. } => decl.clone(),
                },
                type_args: match i {
                    IfaceKey::Decl { type_args, .. } => {
                        type_args.iter().map(|k| self.key(k)).collect()
                    }
                },
            }),
            BoundTarget::Type(t) => BoundTarget::Type(self.key(t)),
            BoundTarget::Union(ts) => BoundTarget::Union(ts.iter().map(|t| self.key(t)).collect()),
        };
        BoundRow {
            param: b.param.clone(),
            bound,
        }
    }
}

impl Compile<'_> {
    /// Materialize an open key (with `GenericParam` leaves) into a local
    /// type row (template typecheck / template closure).
    pub(crate) fn intern_open_key(&mut self, key: &TypeKey) -> Result<TypeId, PlaceError> {
        if let Some(id) = self.types.lookup_key(key) {
            return Ok(id);
        }
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        match key {
            TypeKey::GenericParam(g) => {
                let n = self
                    .decl(&g.owner)
                    .and_then(|d| match &d.kind {
                        DeclSpec::Struct { generics, .. }
                        | DeclSpec::Enum { generics, .. }
                        | DeclSpec::Interface { generics, .. }
                        | DeclSpec::Method { generics, .. }
                        | DeclSpec::Function { generics, .. } => {
                            generics.iter().find(|n| n.id == g.param.id).cloned()
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| g.param.clone());
                let decl = crate::filed::PkgFiled {
                    pkg: g.owner.pkg.clone(),
                    at: crate::filed::InFile::new(
                        g.owner.module,
                        rut_ast::AnyHandle {
                            kind: g.owner.node.kind,
                            idx: g.owner.node.idx,
                        },
                    ),
                };
                Ok(self.types.param_placeholder(decl, n))
            }
            TypeKey::Decl { decl, type_args } => {
                let reserved = self.types.reserve_key(key);
                let entry = self.decl(decl).cloned().ok_or(PlaceError::Diagnostic)?;
                let generics = match &entry.kind {
                    DeclSpec::Struct { generics, .. }
                    | DeclSpec::Enum { generics, .. }
                    | DeclSpec::Interface { generics, .. } => generics.clone(),
                    _ => Vec::new(),
                };
                match &entry.kind {
                    DeclSpec::Struct {
                        fields,
                        linkage,
                        requires,
                        ..
                    } => {
                        let subst = Substitution::new(decl, &generics, type_args);
                        let mut out = Vec::new();
                        for f in fields {
                            let fk = subst.key(&f.ty);
                            let ty = self.intern_open_key(&fk)?;
                            out.push(FieldInfo {
                                name: f.name.clone(),
                                ty,
                                vis: f.vis,
                                is_const: f.is_const,
                            });
                        }
                        if *linkage == crate::vocab::Linkage::Intrinsic {
                            out.push(self.types.intrinsic_hidden_field(&mut self.names));
                        }
                        self.types.row_mut(reserved).kind = TyKind::Struct { fields: out };
                        let requires = requires.clone();
                        for row in &requires {
                            let bounded = subst.bound(row);
                            match bounded.bound {
                                crate::keyed::BoundTarget::Iface(ik) => {
                                    self.place_iface(&ik, ModuleFileSpan::NONE)?;
                                }
                                crate::keyed::BoundTarget::Type(tk) => {
                                    self.intern_open_key(&tk)?;
                                }
                                crate::keyed::BoundTarget::Union(tks) => {
                                    for tk in tks {
                                        self.intern_open_key(&tk)?;
                                    }
                                }
                            }
                        }
                    }
                    DeclSpec::Enum { members, .. } => {
                        self.types.row_mut(reserved).kind = TyKind::Enum {
                            members: members.clone(),
                        };
                    }
                    _ => {
                        self.types.row_mut(reserved).kind = TyKind::Err;
                    }
                }
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Array(e) => {
                let e = self.intern_open_key(e)?;
                let reserved = self.types.reserve_key(key);
                self.types.row_mut(reserved).kind = TyKind::Array { elem: e };
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Opt(e) => {
                let e = self.intern_open_key(e)?;
                let reserved = self.types.reserve_key(key);
                self.types.row_mut(reserved).kind = TyKind::Opt { elem: e };
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Map(k, v) => {
                let k = self.intern_open_key(k)?;
                let v = self.intern_open_key(v)?;
                let reserved = self.types.reserve_key(key);
                self.types.row_mut(reserved).kind = TyKind::Map { key: k, val: v };
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Tuple(ts) => {
                let elems: Vec<TypeId> = ts
                    .iter()
                    .map(|t| self.intern_open_key(t))
                    .collect::<Result<_, _>>()?;
                let reserved = self.types.reserve_key(key);
                self.types.row_mut(reserved).kind = TyKind::Struct {
                    fields: elems
                        .into_iter()
                        .enumerate()
                        .map(|(i, ty)| FieldInfo {
                            name: Name::new(sym::TUPLE, i.to_string()),
                            ty,
                            vis: FieldVis::Pub,
                            is_const: false,
                        })
                        .collect(),
                };
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Fn { params, ret } => {
                let ps: Vec<TypeId> = params
                    .iter()
                    .map(|t| self.intern_open_key(t))
                    .collect::<Result<_, _>>()?;
                let r = self.intern_open_key(ret)?;
                let reserved = self.types.reserve_key(key);
                self.types.row_mut(reserved).kind = TyKind::Fn { params: ps, ret: r };
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Future(e) => {
                let e = self.intern_open_key(e)?;
                let reserved = self.types.reserve_key(key);
                self.types.row_mut(reserved).kind = TyKind::Future { elem: e };
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Member { .. } | TypeKey::CaptureCell { .. } | TypeKey::Derived { .. } => {
                self.place(key, ModuleFileSpan::NONE)
            }
            TypeKey::IfaceObj(iface) => {
                let reserved = self.types.reserve_key(key);
                let id = self.place_iface(iface, ModuleFileSpan::NONE)?;
                let desc = self.types.ifaces().get(id as usize).cloned();
                if let Some(d) = desc {
                    self.types.row_mut(reserved).kind = TyKind::IfaceObj {
                        iface_id: id,
                        base: d.base,
                        args: d.args,
                    };
                }
                let label = self.ty_name_key(key);
                self.types.row_mut(reserved).name = label;
                Ok(reserved)
            }
            TypeKey::Fixed(id) => Ok(*id),
        }
    }

    /// Resolve a body key to a local body id: specialize a template when
    /// the key names one (own or foreign), else reserve/reuse its keyed slot.
    pub(crate) fn body_fid(&mut self, key: &BodyKey, at: ModuleFileSpan) -> TcResult<u32> {
        let BodyKey::Node { node, type_args } = key;
        let tpl = self.template(node).cloned();
        if let Some(tpl) = tpl {
            return self.specialize(&tpl, type_args, at).map(|b| b.0);
        }
        Ok(self.build.body_slot_at(key.clone(), at).0)
    }

    /// Enumerate closed-union exported generics and specialize each
    /// concrete combination: every generic parameter of an exported generic
    /// function must carry a `requires` bound whose members are all concrete
    /// types (a trait member admits infinitely many satisfiers — that decl
    /// stays on the template lane). Each member combination is specialized
    /// here so a closed-union body's per-member folds and vtable fills are
    /// real bodies before the last `build_vtables` pass.
    pub(crate) fn enumerate_closed_unions(&mut self) -> TcResult<()> {
        let decls = self.build.decls().to_vec();
        let templates = self.build.templates().to_vec();
        for entry in decls {
            if entry.vis != rut_ast::Vis::Pub {
                continue;
            }
            let DeclSpec::Function {
                generics, requires, ..
            } = &entry.kind
            else {
                continue;
            };
            if generics.is_empty() {
                continue;
            }
            let mut per_param: Vec<Vec<TypeKey>> = Vec::new();
            let mut closed = true;
            for g in generics {
                let Some(row) = requires
                    .iter()
                    .find(|r| r.param.owner == entry.key && r.param.param.id == g.id)
                else {
                    closed = false;
                    break;
                };
                let keys: Vec<TypeKey> = match &row.bound {
                    crate::keyed::BoundTarget::Type(k) => vec![k.clone()],
                    crate::keyed::BoundTarget::Union(ts) => ts.clone(),
                    crate::keyed::BoundTarget::Iface(_) => Vec::new(),
                };
                if keys.is_empty()
                    || keys
                        .iter()
                        .any(|k| k.mentions_generic_param() || matches!(k, TypeKey::IfaceObj(_)))
                {
                    closed = false;
                    break;
                }
                per_param.push(keys);
            }
            if !closed {
                continue;
            }
            let Some(tpl) = templates.iter().find(|t| t.decl == entry.key).cloned() else {
                continue;
            };
            let mut combos: Vec<Vec<TypeKey>> = vec![Vec::new()];
            for members in &per_param {
                let mut next = Vec::new();
                for combo in &combos {
                    for m in members {
                        let mut c = combo.clone();
                        c.push(m.clone());
                        next.push(c);
                    }
                }
                combos = next;
            }
            for combo in combos {
                // place the member keys before shape_of/lowering reads them
                for key in &combo {
                    if self.types.lookup_key(key).is_none() && !matches!(key, TypeKey::Fixed(_)) {
                        self.place(key, ModuleFileSpan::NONE).map_err(|e| {
                            let _ = e.record(self, ModuleFileSpan::NONE);
                        })?;
                    }
                }
                let _ = self.specialize(&tpl, &combo, ModuleFileSpan::NONE)?;
            }
        }
        Ok(())
    }

    /// Specialize a template at concrete `type_args`: substitute its typed
    /// IR, place every concrete key, re-check the placeholder-deferred
    /// verdicts against the now-concrete types, lower it into the keyed
    /// body slot.
    pub(crate) fn specialize(
        &mut self,
        tpl: &Template,
        type_args: &[TypeKey],
        at: ModuleFileSpan,
    ) -> TcResult<LocalBody> {
        if let Some(body) = self.build.find_specialization(&tpl.decl, type_args) {
            return Ok(body);
        }
        let tpl = tpl.clone();
        let type_args = type_args.to_vec();
        let diag = self.diag(
            at,
            format!(
                "generic instantiation cycle: `{}` instantiates itself",
                tpl.name.text
            ),
        );
        let _guard = self
            .build
            .enter_cycle(tpl.decl.clone(), tpl.decl.pkg.clone(), diag)?;
        let key = BodyKey::Node {
            node: tpl.decl.clone(),
            type_args: type_args.clone(),
        };
        let slot = self.build.body_slot(key.clone());
        self.build.record_specialization(Specialization {
            generic: tpl.decl.clone(),
            type_args: type_args.clone(),
            body: slot,
        });
        let mut ir = tpl.ir.substitute(&tpl.params, &type_args);
        let mut keys = Vec::new();
        let mut refs = Vec::new();
        scan_ir(&ir, &mut keys, &mut refs);
        let result = (|| -> TcResult<LocalBody> {
            self.place_keys(&keys, at)?;
            self.recheck_specialized(&tpl, &key, &mut ir)?;
            let shape = self.shape_of(&tpl, &type_args);
            self.lower_body(key, &ir, shape)
        })();
        if result.is_err() {
            self.build.undo_specialization(&tpl.decl, &type_args);
        }
        result
    }

    /// Re-check the placeholder-deferred verdicts of a specialized body's
    /// typed IR now that substitution made its types concrete: every
    /// condition is exact `boolean`, every cast is numeric-only, and `%` /
    /// `%=` are integer-only. Runs in the template declaration's owner
    /// context so a diagnostic carries that owner's file label.
    fn recheck_specialized(
        &mut self,
        tpl: &Template,
        key: &BodyKey,
        ir: &mut TypedIr,
    ) -> TcResult<()> {
        let pkg = tpl.decl.pkg.clone();
        let module = tpl.decl.module;
        let body = key.clone();
        self.in_owner(pkg, module, Some(body), |this| this.recheck_ir(ir))
    }

    fn recheck_ir(&mut self, ir: &mut TypedIr) -> TcResult<()> {
        for idx in 0..ir.nodes.len() {
            let sp = ir.span(crate::typed::IrNode(idx as u32));
            if matches!(
                &ir.nodes[idx].kind,
                Kind::Lambda { .. } | Kind::AsyncBlock { .. }
            ) {
                if let Kind::Lambda { child } | Kind::AsyncBlock { child } = &mut ir.nodes[idx].kind
                {
                    self.recheck_ir(&mut child.ir)?;
                }
                continue;
            }
            let kind = ir.nodes[idx].kind.clone();
            match kind {
                Kind::IfStmt { cond, .. }
                | Kind::IfExpr { cond, .. }
                | Kind::While { cond, .. }
                | Kind::ForC { cond, .. } => {
                    let Some(ty) = self.specialized_key_type(&ir.node(cond).ty) else {
                        continue;
                    };
                    if ty != TY_BOOL && !self.deferred_recheck_type(ty) {
                        let name = self.ty_name(ty).text.to_string();
                        self.err(
                            ir.span(cond),
                            format!(
                                "condition must be `boolean` — found `{name}`; there is no truthiness coercion"
                            ),
                        );
                        return Err(());
                    }
                }
                Kind::Cast { from, to, .. } => {
                    let Some(from) = self.specialized_key_type(&from) else {
                        continue;
                    };
                    let Some(to) = self.specialized_key_type(&to) else {
                        continue;
                    };
                    if self.deferred_recheck_type(from) || self.deferred_recheck_type(to) {
                        continue;
                    }
                    let to_ok = matches!(
                        self.types.table().kind(to),
                        TyKind::Prim(p) if crate::pkg::state::numeric_prim(*p)
                    );
                    if !to_ok {
                        let name = self.ty_name(to).text.to_string();
                        self.err(
                            sp,
                            format!(
                                "`as` converts between numeric primitives — `{name}` is not one"
                            ),
                        );
                        return Err(());
                    }
                    let from_ok = matches!(
                        self.types.table().kind(from),
                        TyKind::Prim(p) if crate::pkg::state::numeric_prim(*p)
                    );
                    if !from_ok {
                        let name = self.ty_name(from).text.to_string();
                        self.err(
                            sp,
                            format!("`as` converts between numeric primitives — found `{name}`"),
                        );
                        return Err(());
                    }
                }
                Kind::Binary {
                    op: crate::typed::BinKind::Mod,
                    lhs,
                    rhs,
                } => {
                    let Some(lt) = self.specialized_key_type(&ir.node(lhs).ty) else {
                        continue;
                    };
                    let Some(rt) = self.specialized_key_type(&ir.node(rhs).ty) else {
                        continue;
                    };
                    if self.deferred_recheck_type(lt) || self.deferred_recheck_type(rt) {
                        continue;
                    }
                    if lt != rt {
                        let lname = self.ty_name(lt).text.to_string();
                        let rname = self.ty_name(rt).text.to_string();
                        self.err(
                            sp,
                            format!("`%` needs integers — found `{lname}` and `{rname}`"),
                        );
                        return Err(());
                    }
                    let lt_int =
                        matches!(self.types.table().kind(lt), TyKind::Prim(p) if p.is_int());
                    let rt_int =
                        matches!(self.types.table().kind(rt), TyKind::Prim(p) if p.is_int());
                    if !lt_int || !rt_int {
                        let ty = if !lt_int { lt } else { rt };
                        let name = self.ty_name(ty).text.to_string();
                        self.err(sp, format!("`%` needs integers — found `{name}`"));
                        return Err(());
                    }
                }
                Kind::Assign {
                    op: Some(crate::typed::BinKind::Mod),
                    target,
                    value,
                    ..
                } => {
                    let Some(key) = assign_target_key(&target) else {
                        continue;
                    };
                    let Some(ty) = self.specialized_key_type(key) else {
                        continue;
                    };
                    if self.deferred_recheck_type(ty) {
                        continue;
                    }
                    if let Some(value) = value {
                        let Some(vty) = self.specialized_key_type(&ir.node(value).ty) else {
                            continue;
                        };
                        if self.deferred_recheck_type(vty) {
                            continue;
                        }
                        if vty != ty {
                            let tname = self.ty_name(ty).text.to_string();
                            let vname = self.ty_name(vty).text.to_string();
                            self.err(
                                sp,
                                format!("assignment type mismatch: `{tname}` vs `{vname}`"),
                            );
                            return Err(());
                        }
                        if !matches!(self.types.table().kind(vty), TyKind::Prim(p) if p.is_int()) {
                            let name = self.ty_name(vty).text.to_string();
                            self.err(sp, format!("`%` needs integers — found `{name}`"));
                            return Err(());
                        }
                    }
                    if !matches!(self.types.table().kind(ty), TyKind::Prim(p) if p.is_int()) {
                        let name = self.ty_name(ty).text.to_string();
                        self.err(sp, format!("`%` needs integers — found `{name}`"));
                        return Err(());
                    }
                }
                Kind::WhenExpr { scrut, .. } | Kind::When { scrut, .. } => {
                    let Some(st) = self.specialized_key_type(&ir.node(scrut).ty) else {
                        continue;
                    };
                    if let Kind::WhenExpr { arms, .. } | Kind::When { arms, .. } =
                        &mut ir.nodes[idx].kind
                    {
                        self.recheck_when_patterns(st, arms, sp)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn deferred_recheck_type(&self, ty: TypeId) -> bool {
        self.types.is_err(ty)
            || self.types.is_placeholder(ty)
            || self.types.mentions_placeholder(ty)
    }

    fn specialized_key_type(&self, key: &TypeKey) -> Option<TypeId> {
        match key {
            TypeKey::Fixed(id) => Some(*id),
            _ => self.types.lookup_key(key),
        }
    }
    pub(crate) fn shape_of(&self, tpl: &Template, type_args: &[TypeKey]) -> FuncShape {
        let args: Vec<String> = type_args
            .iter()
            .map(|k| self.ty_name_key(k).text.to_string())
            .collect();
        let name = if args.is_empty() {
            tpl.name.text.to_string()
        } else {
            format!("{}<{}>", tpl.name.text, args.join(", "))
        };
        let ir = tpl.ir.substitute(&tpl.params, type_args);
        let params = ir
            .params
            .iter()
            .map(|p| {
                self.types
                    .lookup_key(&p.ty)
                    .unwrap_or(crate::vocab::types::TY_ERR)
            })
            .collect();
        let ret = self
            .types
            .lookup_key(&ir.ret)
            .unwrap_or(crate::vocab::types::TY_NIL);
        FuncShape {
            name: name.into(),
            params,
            ret,
            n_captures: 0,
        }
    }

    /// Typecheck the transitive template closure: exported generic
    /// functions, public generic methods of every declared struct, every
    /// struct's field initializers, and generic call targets reachable from
    /// own bodies and the closure.
    pub(crate) fn typecheck_templates(&mut self) -> TcResult<()> {
        let mut queue: VecDeque<NodeKey> = VecDeque::new();
        let mut visited: HashSet<NodeKey> = HashSet::new();
        let mut templates: Vec<Template> = Vec::new();

        let decls: Vec<DeclEntry> = self.build.decls().to_vec();
        // roots: exported generic functions + public generic methods + all
        // struct field initializers
        for d in &decls {
            match &d.kind {
                DeclSpec::Function { generics, .. } if !generics.is_empty() => {
                    if d.vis == rut_ast::Vis::Pub {
                        queue.push_back(d.key.clone());
                    }
                }
                DeclSpec::Struct {
                    generics,
                    fields,
                    methods,
                    ..
                } => {
                    for mkey in methods {
                        if let Some(m) = decls.iter().find(|e| &e.key == mkey) {
                            let mvis = matches!(
                                &m.kind,
                                DeclSpec::Method {
                                    vis: crate::vocab::types::FieldVis::Pub,
                                    ..
                                }
                            );
                            let mgeneric = match &m.kind {
                                DeclSpec::Method { generics: mg, .. } => !mg.is_empty(),
                                _ => false,
                            };
                            if mvis && (!generics.is_empty() || mgeneric) {
                                queue.push_back(m.key.clone());
                            }
                        }
                    }
                    for f in fields {
                        if f.init.is_some() {
                            queue.push_back(f.key.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        // roots: generic call targets and declared-fill keys in own body IR
        // (the keys stay in the same declared-fill queue as template IR and
        // exported declaration rows)
        let mut root_keys = Vec::new();
        {
            let mut refs = Vec::new();
            for (_key, ir) in self.build.body_ir_entries() {
                scan_ir(ir, &mut root_keys, &mut refs);
            }
            for r in refs {
                queue.push_back(r);
            }
        }
        // roots: declared-fill keys mentioned by exported declaration rows
        for d in &decls {
            if d.vis == rut_ast::Vis::Self_ {
                continue;
            }
            collect_decl_entry_keys(&d.kind, &mut root_keys);
        }
        self.queue_declared_fills(&root_keys, &mut queue);

        while let Some(key) = queue.pop_front() {
            if !visited.insert(key.clone()) {
                continue;
            }
            let entry = decls
                .iter()
                .find(|d| d.key == key)
                .cloned()
                .or_else(|| self.build.decl(&key).cloned());
            let templ = match key.node.kind {
                NodeKindId::Fn => {
                    let Some(entry) = entry else { continue };
                    if !is_generic_target(&entry) {
                        continue;
                    }
                    self.typecheck_function(&entry)?
                }
                NodeKindId::MethodDecl => {
                    let Some(entry) = entry else { continue };
                    let owner = match &entry.kind {
                        DeclSpec::Method { owner, .. } => owner.clone(),
                        _ => continue,
                    };
                    let Some(struct_entry) = decls
                        .iter()
                        .find(|d| d.key == owner)
                        .cloned()
                        .or_else(|| self.build.decl(&owner).cloned())
                    else {
                        continue;
                    };
                    let mgeneric = match &entry.kind {
                        DeclSpec::Method { generics, .. } => !generics.is_empty(),
                        _ => false,
                    };
                    let sgeneric = matches!(&struct_entry.kind, DeclSpec::Struct { generics, .. } if !generics.is_empty());
                    if !mgeneric && !sgeneric {
                        continue;
                    }
                    self.typecheck_method(&entry, &struct_entry)?
                }
                NodeKindId::FieldDecl => {
                    let Some(struct_entry) = decls
                        .iter()
                        .find(|d| match &d.kind {
                            DeclSpec::Struct { fields, .. } => fields.iter().any(|f| f.key == key),
                            _ => false,
                        })
                        .cloned()
                    else {
                        continue;
                    };
                    let Some(field) = (match &struct_entry.kind {
                        DeclSpec::Struct { fields, .. } => {
                            fields.iter().find(|f| f.key == key).cloned()
                        }
                        _ => None,
                    }) else {
                        continue;
                    };
                    self.typecheck_field_init(&struct_entry, &field)?
                }
                _ => continue,
            };
            let Some(tpl) = templ else { continue };
            // scan the new template's IR for generic targets / declared-fill
            // methods / field initializers
            let mut keys = Vec::new();
            let mut refs = Vec::new();
            scan_ir(&tpl.ir, &mut keys, &mut refs);
            for r in refs {
                queue.push_back(r);
            }
            // declared-fill edge: TypeKey::Decl occurrences bring the
            // implementing methods of the owner's own impls into the closure
            self.queue_declared_fills(&keys, &mut queue);
            templates.push(tpl);
        }
        self.build.put_templates(templates);
        Ok(())
    }

    /// The fifth (declared-fill) edge: every `TypeKey::Decl` occurrence in
    /// the scanned keys brings each implementing method of its owner's own
    /// `impls` list (even `public(pkg)`) into the queue when the owner or
    /// method is generic.
    fn queue_declared_fills(&self, keys: &[TypeKey], queue: &mut VecDeque<NodeKey>) {
        let mut decl_keys = Vec::new();
        for k in keys {
            collect_nested_decl_keys(k, &mut decl_keys);
        }
        let decls: Vec<DeclEntry> = self.build.decls().to_vec();
        for dk in decl_keys {
            let entry = decls
                .iter()
                .find(|d| d.key == dk)
                .cloned()
                .or_else(|| self.decl(&dk).cloned());
            let Some(entry) = entry else { continue };
            // A foreign owner ships its own templates; the declared-fill
            // edge closes only this package's own conformance methods.
            if entry.key.pkg != *self.own() {
                continue;
            }
            let DeclSpec::Struct {
                generics,
                methods,
                impls,
                ..
            } = &entry.kind
            else {
                continue;
            };
            let mut impl_methods: Vec<rut_ast::IdentId> = Vec::new();
            for ik in impls {
                let entry = match ik {
                    IfaceKey::Decl { decl, .. } => self.decl(decl).cloned(),
                };
                if let Some(iface) = entry {
                    if let DeclSpec::Interface { methods: im, .. } = iface.kind {
                        for mk in im {
                            if let Some(m) = self.decl(&mk) {
                                impl_methods.push(m.name.id);
                            }
                        }
                    }
                }
            }
            for mkey in methods {
                if let Some(m) = self.decl(mkey) {
                    let include = impl_methods.contains(&m.name.id);
                    let valuable = match &m.kind {
                        DeclSpec::Method { generics: mg, .. } => {
                            !generics.is_empty() || !mg.is_empty()
                        }
                        _ => false,
                    };
                    if include && valuable {
                        queue.push_back(mkey.clone());
                    }
                }
            }
        }
    }

    fn place_keys(&mut self, keys: &[TypeKey], at: ModuleFileSpan) -> TcResult<()> {
        for k in keys {
            self.place_key(k, at)?;
        }
        Ok(())
    }

    fn place_key(&mut self, key: &TypeKey, at: ModuleFileSpan) -> TcResult<()> {
        if key.mentions_generic_param() {
            return Ok(());
        }
        match key {
            TypeKey::Fixed(_) | TypeKey::CaptureCell { .. } => Ok(()),
            _ => {
                if self.types.lookup_key(key).is_some() {
                    return Ok(());
                }
                match self.place(key, at) {
                    Ok(_) => Ok(()),
                    Err(e) => e.record(self, at),
                }
            }
        }
    }

    fn typecheck_field_init(
        &mut self,
        struct_entry: &DeclEntry,
        field: &FieldRow,
    ) -> TcResult<Option<Template>> {
        if field.init.is_none() {
            return Ok(None);
        }
        let DeclSpec::Struct { generics, .. } = &struct_entry.kind else {
            return Ok(None);
        };
        let subst = self.placeholder_subst(&struct_entry.key, generics);
        let key = TypeKey::Decl {
            decl: struct_entry.key.clone(),
            type_args: generics
                .iter()
                .map(|g| {
                    TypeKey::GenericParam(GenericParamKey {
                        owner: struct_entry.key.clone(),
                        param: g.clone(),
                    })
                })
                .collect(),
        };
        let sty = self
            .in_owner(
                struct_entry.key.pkg.clone(),
                struct_entry.key.module,
                None,
                |this| this.intern_open_key(&key),
            )
            .map_err(|e| {
                let _ = e.record(self, ModuleFileSpan::NONE);
            })?;
        let owner_any = InFile::new(struct_entry.key.module, any_handle(&struct_entry.key));
        let init_node: InFile<Handle<FieldDeclNode>> = InFile::new(
            field.key.module,
            AnyHandle {
                kind: field.key.node.kind,
                idx: field.key.node.idx,
            }
            .downcast::<FieldDeclNode>()
            .ok_or(())?,
        );
        let ir =
            crate::pkg::body::FnCompiler::field_init_ir(self, &subst, sty, owner_any, init_node)?;
        let name = crate::vocab::Name::new(
            struct_entry.name.id,
            format!("{}$init.{}", struct_entry.name.text, field.name.text),
        );
        Ok(Some(Template {
            decl: field.key.clone(),
            name,
            params: generic_param_keys(&struct_entry.key, generics),
            ir,
        }))
    }

    fn typecheck_method(
        &mut self,
        entry: &DeclEntry,
        struct_entry: &DeclEntry,
    ) -> TcResult<Option<Template>> {
        let Some(node) = self.find_method(&entry.key) else {
            return Ok(None);
        };
        let md = node.get(self.scope.files());
        if md.body.is_none() {
            return Ok(None);
        }
        let struct_generics = match &struct_entry.kind {
            DeclSpec::Struct { generics, .. } => generics.clone(),
            _ => Vec::new(),
        };
        let method_generics = match &entry.kind {
            DeclSpec::Method { generics, .. } => generics.clone(),
            _ => Vec::new(),
        };
        if struct_generics.is_empty() && method_generics.is_empty() {
            return Ok(None);
        }
        let mut subst = Vec::new();
        for g in &struct_generics {
            let id = self
                .types
                .param_placeholder(pkg_filed(&struct_entry.key), g.clone());
            subst.push((g.clone(), id));
        }
        for g in &method_generics {
            let id = self
                .types
                .param_placeholder(pkg_filed(&entry.key), g.clone());
            subst.push((g.clone(), id));
        }
        let inst = BodySpec {
            key: BodyNode::Method(self.scope.in_pkg(node)),
            subst,
        };
        let ir = crate::pkg::body::FnCompiler::compile(self, &inst)?;
        let Some(ir) = ir else {
            return Ok(None);
        };
        let mut params = generic_param_keys(&struct_entry.key, &struct_generics);
        params.extend(generic_param_keys(&entry.key, &method_generics));
        Ok(Some(Template {
            decl: entry.key.clone(),
            name: entry.name.clone(),
            params,
            ir,
        }))
    }

    fn typecheck_function(&mut self, entry: &DeclEntry) -> TcResult<Option<Template>> {
        let Some(node) = self.find_fn(&entry.key) else {
            return Ok(None);
        };
        let fd = node.get(self.scope.files());
        if fd.body.is_none() {
            return Ok(None);
        }
        let generics = entry_generics(entry);
        if generics.is_empty() {
            return Ok(None);
        }
        let subst = self.placeholder_subst(&entry.key, &generics);
        let inst = BodySpec {
            key: BodyNode::Free(self.scope.in_pkg(node)),
            subst,
        };
        let ir = crate::pkg::body::FnCompiler::compile(self, &inst)?;
        let Some(ir) = ir else {
            return Ok(None);
        };
        Ok(Some(Template {
            decl: entry.key.clone(),
            name: entry.name.clone(),
            params: generic_param_keys(&entry.key, &generics),
            ir,
        }))
    }

    fn find_method(&self, key: &NodeKey) -> Option<InFile<Handle<MethodDeclNode>>> {
        self.decl(key)?;
        let any = AnyHandle {
            kind: key.node.kind,
            idx: key.node.idx,
        };
        any.downcast::<MethodDeclNode>()
            .map(|h| InFile::new(key.module, h))
    }

    fn find_fn(&self, key: &NodeKey) -> Option<InFile<Handle<FnNode>>> {
        self.decl(key)?;
        let any = AnyHandle {
            kind: key.node.kind,
            idx: key.node.idx,
        };
        any.downcast::<FnNode>().map(|h| InFile::new(key.module, h))
    }

    fn placeholder_subst(
        &mut self,
        key: &NodeKey,
        generics: &[crate::vocab::Name],
    ) -> Vec<(crate::vocab::Name, TypeId)> {
        generics
            .iter()
            .map(|g| {
                let id = self.types.param_placeholder(pkg_filed(key), g.clone());
                (g.clone(), id)
            })
            .collect()
    }
}

/// A literal pattern's canonical, comparable value key.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum LitKey {
    Int(u64),
    Float(u64),
    Str(Box<str>),
    Bool(bool),
    Nil,
}

/// A resolved pattern's canonical key for duplicate/unreachable/coverage.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum PatternKey {
    Wild,
    Lit { ty: TypeKey, value: LitKey },
    Enum { enum_ty: TypeKey, member: u32 },
}

/// One resolved pattern: its recorded plan, canonical key, source span and
/// source text (for diagnostics).
pub(crate) struct ResolvedPat {
    pub(crate) plan: crate::typed::PatternPlan,
    pub(crate) key: PatternKey,
    pub(crate) span: ModuleFileSpan,
    pub(crate) text: String,
}

pub(crate) fn lit_key(v: &crate::typed::LitVal) -> LitKey {
    use crate::typed::LitVal as L;
    match v {
        L::Int(bits, _) => LitKey::Int(*bits),
        L::Float(bits, _) => LitKey::Float(*bits),
        L::Str(s) | L::RawStr(s) => LitKey::Str(s.clone()),
        L::Bool(b) => LitKey::Bool(*b),
        L::Nil => LitKey::Nil,
    }
}

/// The inclusive signed range of an integer primitive.
fn pat_int_range(p: PrimTy) -> (i128, i128) {
    match p {
        PrimTy::U8 => (0, u8::MAX as i128),
        PrimTy::U16 => (0, u16::MAX as i128),
        PrimTy::U32 => (0, u32::MAX as i128),
        PrimTy::U64 => (0, u64::MAX as i128),
        PrimTy::I8 => (i8::MIN as i128, i8::MAX as i128),
        PrimTy::I16 => (i16::MIN as i128, i16::MAX as i128),
        PrimTy::I32 => (i32::MIN as i128, i32::MAX as i128),
        PrimTy::I64 => (i64::MIN as i128, i64::MAX as i128),
        _ => (i64::MIN as i128, i64::MAX as i128),
    }
}

/// The smallest honest integer suffix for an unsuffixed value with no
/// numeric target: `i64` when it fits, else `u64` for a non-negative
/// value; a negative value below `i64::MIN` fits no suffix.
fn pat_honest_int_suffix(v: i128) -> Option<&'static str> {
    if (i64::MIN as i128..=i64::MAX as i128).contains(&v) {
        Some("i64")
    } else if v >= 0 && v <= u64::MAX as i128 {
        Some("u64")
    } else {
        None
    }
}

impl Compile<'_> {
    fn numeric_pattern_hint(&self, expected: Option<TypeId>) -> Option<TypeId> {
        match expected {
            Some(e) => match self.types.table().kind(e).clone() {
                TyKind::Opt { elem }
                    if matches!(self.types.table().kind(elem), TyKind::Prim(_)) =>
                {
                    Some(elem)
                }
                _ => Some(e),
            },
            None => None,
        }
    }

    /// Pattern-literal resolution: the one typed-literal door for a
    /// `when` pattern literal against the concrete scrutinee type (the
    /// pattern compile and the template specialization recheck share it).
    pub(crate) fn resolve_pattern_lit(
        &mut self,
        lit: rut_ast::Lit,
        negated: bool,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<(TypeId, crate::typed::LitVal)> {
        use crate::typed::LitVal;
        if negated && !matches!(lit, rut_ast::Lit::Int(..) | rut_ast::Lit::Float(..)) {
            self.err(sp, "negation needs a number");
            return Err(());
        }
        match lit {
            rut_ast::Lit::Int(v, sfx) => {
                let signed = if negated { -(v as i128) } else { v as i128 };
                let hint_ty = self.numeric_pattern_hint(expected);
                let expected_prim = match hint_ty.map(|e| self.types.table().kind(e).clone()) {
                    Some(TyKind::Prim(p)) => Some(p),
                    _ => None,
                };
                let ty = match sfx {
                    Some(s) => crate::pkg::state::int_suffix_ty(s),
                    None => {
                        let outside_i32 = signed < i32::MIN as i128 || signed > i32::MAX as i128;
                        match expected_prim {
                            Some(p) if p.is_int() => {
                                let (min, max) = pat_int_range(p);
                                if signed < min || signed > max {
                                    self.err(
                                        sp,
                                        format!(
                                            "integer literal {signed} does not fit `{}`",
                                            p.name()
                                        ),
                                    );
                                    return Err(());
                                }
                                if outside_i32 {
                                    self.err(sp, format!(
                                        "integer literal {signed} exceeds the `i32` default — add an explicit suffix like `{}`",
                                        p.name()
                                    ));
                                    return Err(());
                                }
                                hint_ty.expect("an int expected hint has a type")
                            }
                            Some(p) if p.is_float() => {
                                if outside_i32 {
                                    self.err(sp, format!(
                                        "integer literal {signed} exceeds the `i32` default — in a float position write `{signed}.0`"
                                    ));
                                    return Err(());
                                }
                                hint_ty.expect("a float expected hint has a type")
                            }
                            _ => {
                                if outside_i32 {
                                    let hint = match pat_honest_int_suffix(signed) {
                                        Some(suffix) => {
                                            format!(" — add an explicit suffix like `{suffix}`")
                                        }
                                        None => " — no integer suffix fits it".to_string(),
                                    };
                                    self.err(
                                        sp,
                                        format!(
                                            "integer literal {signed} exceeds the `i32` default{hint}"
                                        ),
                                    );
                                    return Err(());
                                }
                                TY_I32
                            }
                        }
                    }
                };
                let TyKind::Prim(p) = self.types.table().kind(ty).clone() else {
                    return Ok((ty, LitVal::Int(signed as i64 as u64, sfx)));
                };
                if p.is_float() {
                    return Ok((ty, LitVal::Float((signed as f64).to_bits(), None)));
                }
                let (min, max) = pat_int_range(p);
                if signed < min || signed > max {
                    self.err(
                        sp,
                        format!(
                            "integer literal {signed} does not fit `{}`",
                            self.ty_name(ty).text
                        ),
                    );
                    return Err(());
                }
                Ok((ty, LitVal::Int(signed as i64 as u64, sfx)))
            }
            rut_ast::Lit::Float(raw_bits, sfx) => {
                let val = f64::from_bits(raw_bits);
                let val = if negated { -val } else { val };
                if sfx.is_none() && (!val.is_finite() || val.abs() > f32::MAX as f64) {
                    self.err(
                        sp,
                        format!(
                            "float literal {:e} exceeds the `f32` default — add an explicit `f64` suffix",
                            val
                        ),
                    );
                    return Err(());
                }
                let ty = match sfx {
                    Some(s) => crate::pkg::state::float_suffix_ty(s),
                    None => match self.numeric_pattern_hint(expected) {
                        Some(e)
                            if matches!(
                                self.types.table().kind(e),
                                TyKind::Prim(p) if p.is_float()
                            ) =>
                        {
                            e
                        }
                        _ => TY_F32,
                    },
                };
                Ok((ty, LitVal::Float(val.to_bits(), sfx)))
            }
            rut_ast::Lit::Nil => {
                let ty = match expected {
                    Some(e) if matches!(self.types.table().kind(e), TyKind::Opt { .. }) => e,
                    _ => TY_NIL,
                };
                Ok((ty, LitVal::Nil))
            }
            rut_ast::Lit::Str(s) => Ok((TY_STR, LitVal::Str(s.into()))),
            rut_ast::Lit::RawStr(s) => Ok((TY_STR, LitVal::RawStr(s.into()))),
            rut_ast::Lit::Bool(b) => Ok((TY_BOOL, LitVal::Bool(b))),
        }
    }

    /// Duplicate and reachability analysis over flattened patterns in
    /// source order. Exact duplicates win over unreachable diagnostics.
    pub(crate) fn check_pattern_order(
        &mut self,
        resolved: &[ResolvedPat],
        st: TypeId,
    ) -> TcResult<()> {
        let enum_len = match self.types.table().kind(st) {
            TyKind::Enum { members } => Some(members.len()),
            _ => None,
        };
        let is_bool = st == TY_BOOL;
        let mut seen: Vec<PatternKey> = Vec::new();
        let mut prior_complete = false;
        let mut had_diag = false;
        for pat in resolved {
            if seen.contains(&pat.key) {
                self.err(pat.span, format!("duplicate pattern `{}`", pat.text));
                had_diag = true;
                continue;
            }
            if prior_complete {
                self.err(
                    pat.span,
                    format!(
                        "unreachable pattern `{}` — an earlier pattern already matches it",
                        pat.text
                    ),
                );
                had_diag = true;
                continue;
            }
            seen.push(pat.key.clone());
            match &pat.key {
                PatternKey::Wild => prior_complete = true,
                PatternKey::Enum { enum_ty, .. } if enum_len.is_some() => {
                    let covered = seen
                        .iter()
                        .filter(
                            |k| matches!(k, PatternKey::Enum { enum_ty: et, .. } if et == enum_ty),
                        )
                        .count();
                    if covered >= enum_len.unwrap_or(usize::MAX) {
                        prior_complete = true;
                    }
                }
                PatternKey::Lit {
                    ty,
                    value: LitKey::Bool(_),
                } if is_bool => {
                    let has = |want: bool| {
                        seen.iter().any(|k| {
                            matches!(
                                k,
                                PatternKey::Lit { ty: t, value: LitKey::Bool(b) }
                                    if t == ty && *b == want
                            )
                        })
                    };
                    if has(true) && has(false) {
                        prior_complete = true;
                    }
                }
                _ => {}
            }
        }
        if had_diag {
            Err(())
        } else {
            Ok(())
        }
    }

    /// Exhaustiveness over resolved canonical keys (only when no wildcard
    /// is present and every pattern resolved cleanly).
    pub(crate) fn check_pattern_coverage(
        &mut self,
        resolved: &[ResolvedPat],
        st: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if let TyKind::Enum { members } = self.types.table().kind(st) {
            if members.is_empty() {
                self.err(
                    sp,
                    format!(
                        "`when` over empty enum `{}` has no members to cover",
                        self.ty_name(st).text
                    ),
                );
                return Err(());
            }
        }
        if resolved.iter().any(|p| p.key == PatternKey::Wild) {
            return Ok(());
        }
        let scrut_key = self.types.key_of(st);
        match self.types.table().kind(st).clone() {
            TyKind::Enum { members } => {
                let missing: Vec<String> = members
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| {
                        !resolved.iter().any(|p| {
                            matches!(
                                &p.key,
                                PatternKey::Enum { enum_ty, member }
                                    if *enum_ty == scrut_key && *member == *i as u32
                            )
                        })
                    })
                    .map(|(_, (m, _))| format!("`{}`", m.text))
                    .collect();
                if missing.is_empty() {
                    return Ok(());
                }
                let verb = if missing.len() == 1 { "is" } else { "are" };
                self.err(
                    sp,
                    format!(
                        "`when` over an enum must be exhaustive — {} {verb} not covered and there is no `else` arm",
                        missing.join(" and ")
                    ),
                );
                Err(())
            }
            _ if st == TY_BOOL => {
                let has = |want: bool| {
                    resolved.iter().any(|p| {
                        matches!(
                            &p.key,
                            PatternKey::Lit { ty, value: LitKey::Bool(b) }
                                if *ty == scrut_key && *b == want
                        )
                    })
                };
                let missing: Vec<&str> = [("true", true), ("false", false)]
                    .into_iter()
                    .filter_map(|(name, bit)| (!has(bit)).then_some(name))
                    .collect();
                if missing.is_empty() {
                    return Ok(());
                }
                let names = missing
                    .iter()
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(" and ");
                let verb = if missing.len() == 1 { "is" } else { "are" };
                self.err(
                    sp,
                    format!(
                        "`when` over `boolean` must cover `true` and `false` — {names} {verb} not covered"
                    ),
                );
                Err(())
            }
            _ => {
                self.err(
                    sp,
                    format!(
                        "`when` over `{}` needs an `else` arm — only enums and `boolean` are enumerable",
                        self.ty_name(st).text
                    ),
                );
                Err(())
            }
        }
    }

    /// Specialization recheck of a template-deferred `when`: resolve every
    /// deferred pattern against the now-concrete scrutinee type, then run
    /// the same duplicate/unreachable/coverage verdicts the direct compile
    /// runs, and rewrite the concrete plans (`Always`/`Lit`/`Enum`).
    pub(crate) fn recheck_when_patterns(
        &mut self,
        st: TypeId,
        arms: &mut [crate::typed::WhenArmIr],
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if !arms.iter().any(|a| !a.deferred.is_empty()) {
            return Ok(());
        }
        let scrut_key = self.types.key_of(st);
        let mut resolved: Vec<ResolvedPat> = Vec::new();
        for arm in arms.iter_mut() {
            for i in 0..arm.pats.len() {
                let Some(d) = arm.deferred.get(i).cloned() else {
                    continue;
                };
                let (plan, rp) = if let Some(dl) = d.lit {
                    let (lty, value) =
                        self.resolve_pattern_lit(dl.lit, dl.negated, Some(st), d.span)?;
                    if lty != st {
                        self.err(
                            d.span,
                            format!(
                                "`when` pattern `{}` does not match the scrutinee type `{}`",
                                d.text,
                                self.ty_name(st).text
                            ),
                        );
                        return Err(());
                    }
                    let ty = self.types.key_of(lty);
                    let plan = crate::typed::PatternPlan::Lit {
                        lit: value.clone(),
                        ty: ty.clone(),
                        scrut_ty: scrut_key.clone(),
                    };
                    let rp = ResolvedPat {
                        plan: plan.clone(),
                        key: PatternKey::Lit {
                            ty,
                            value: lit_key(&value),
                        },
                        span: d.span,
                        text: d.text.to_string(),
                    };
                    (plan, rp)
                } else {
                    match arm.pats.get(i).cloned() {
                        Some(crate::typed::PatternPlan::Always) => {
                            let plan = crate::typed::PatternPlan::Always;
                            let rp = ResolvedPat {
                                plan: plan.clone(),
                                key: PatternKey::Wild,
                                span: d.span,
                                text: d.text.to_string(),
                            };
                            (plan, rp)
                        }
                        Some(crate::typed::PatternPlan::Enum { enum_ty, member }) => {
                            if enum_ty != scrut_key {
                                self.err(
                                    d.span,
                                    format!(
                                        "`when` pattern `{}` does not match the scrutinee type `{}`",
                                        d.text,
                                        self.ty_name(st).text
                                    ),
                                );
                                return Err(());
                            }
                            let plan = crate::typed::PatternPlan::Enum {
                                enum_ty: enum_ty.clone(),
                                member,
                            };
                            let rp = ResolvedPat {
                                plan: plan.clone(),
                                key: PatternKey::Enum { enum_ty, member },
                                span: d.span,
                                text: d.text.to_string(),
                            };
                            (plan, rp)
                        }
                        _ => {
                            self.err(
                                d.span,
                                format!("deferred `when` pattern `{}` has no plan", d.text),
                            );
                            return Err(());
                        }
                    }
                };
                arm.pats[i] = plan;
                resolved.push(rp);
            }
        }
        self.check_pattern_order(&resolved, st)?;
        self.check_pattern_coverage(&resolved, st, sp)?;
        for arm in arms.iter_mut() {
            arm.deferred.clear();
        }
        Ok(())
    }
}
