//! The crossing context and placement of keys into the compile's table.

use crate::pkg::Compile;
use rut_ast::lexer::diag::Diag;
use rut_ir::types::{FieldInfo, FieldVis, TyKind, TypeId};
use rut_ir::Name;

use crate::keyed::{
    BodyKey, DeclSpec, IfaceBase, IfaceKey, MemberAccess, MemberKey, MemberSig, NodeKey,
    PlaceError, Template, TypeKey,
};
use crate::pkg::label::CompileLabels;
use crate::pkg::state::{TcResult, Types};
use crate::pkg::templates::Substitution;
use crate::session::files::ModuleFileSpan;

impl Types {
    pub(crate) fn reserve_key(&mut self, key: &TypeKey) -> TypeId {
        let label = Name::new(rut_ir::sym::ERR, "?");
        self.push_row(TyKind::Err, key.clone(), label)
    }

    pub(crate) fn unreserve_key(&mut self, key: &TypeKey) {
        self.forget_key(key);
    }
}

impl Compile<'_> {
    pub(crate) fn place_iface_obj(
        &mut self,
        iface: &IfaceKey,
        _key: &TypeKey,
        reserved: TypeId,
        at: ModuleFileSpan,
    ) -> Result<(), PlaceError> {
        let id = self.place_iface(iface, at)?;
        let desc = self.types.ifaces().get(id as usize).cloned();
        if let Some(d) = desc {
            self.types.row_mut(reserved).kind = TyKind::IfaceObj {
                iface_id: id,
                base: d.base,
                args: d.args,
            };
        }
        Ok(())
    }
    pub(crate) fn place_shape(
        &mut self,
        key: &TypeKey,
        reserved: TypeId,
        at: ModuleFileSpan,
    ) -> Result<(), PlaceError> {
        use crate::pkg::state::TypeComposing;
        let composed = match key {
            TypeKey::Array(elem) => {
                let elem = self.place(elem, at)?;
                TypeComposing::array(elem)
            }
            TypeKey::Opt(elem) => {
                let elem = self.place(elem, at)?;
                TypeComposing::opt(elem)
            }
            TypeKey::Map(k, v) => {
                let k = self.place(k, at)?;
                let v = self.place(v, at)?;
                TypeComposing::map(k, v)
            }
            TypeKey::Tuple(ts) => {
                let elems: Vec<TypeId> = ts
                    .iter()
                    .map(|t| self.place(t, at))
                    .collect::<Result<_, _>>()?;
                TypeComposing::tuple(elems)
            }
            TypeKey::Fn { params, ret } => {
                let ps: Vec<TypeId> = params
                    .iter()
                    .map(|t| self.place(t, at))
                    .collect::<Result<_, _>>()?;
                let r = self.place(ret, at)?;
                TypeComposing::fn_(ps, r)
            }
            TypeKey::Future(elem) => {
                let elem = self.place(elem, at)?;
                TypeComposing::future(elem)
            }
            _ => {
                self.types.row_mut(reserved).kind = TyKind::Err;
                return Ok(());
            }
        };
        let id = composed.intern(&mut self.types, &mut self.names);
        if id != reserved {
            let kind = self.types.table().kind(id).clone();
            self.types.row_mut(reserved).kind = kind;
        }
        Ok(())
    }
    pub(crate) fn place_decl(
        &mut self,
        decl: &NodeKey,
        type_args: &[TypeKey],
        key: &TypeKey,
        reserved: TypeId,
        at: ModuleFileSpan,
    ) -> Result<(), PlaceError> {
        let entry = if decl.pkg == *self.own() {
            self.build.decl(decl).cloned()
        } else {
            self.inputs
                .owner_of(key)
                .and_then(|d| d.decl(decl))
                .cloned()
        }
        .ok_or(PlaceError::Diagnostic)?;
        let generics = match &entry.kind {
            DeclSpec::Struct { generics, .. }
            | DeclSpec::Enum { generics, .. }
            | DeclSpec::Interface { generics, .. } => generics.clone(),
            _ => Vec::new(),
        };
        let local_args: Vec<TypeId> = type_args
            .iter()
            .map(|t| self.place(t, at))
            .collect::<Result<_, _>>()?;
        let subst = Substitution::new(decl, &generics, type_args);
        match &entry.kind {
            DeclSpec::Struct {
                fields,
                linkage,
                impls,
                crossable_impls,
                requires,
                ..
            } => {
                let mut out = Vec::new();
                for f in fields {
                    let fk = subst.key(&f.ty);
                    let ty = self.place(&fk, at)?;
                    out.push(FieldInfo {
                        name: f.name.clone(),
                        ty,
                        vis: f.vis,
                        is_const: f.is_const,
                    });
                }
                if *linkage == rut_ir::Linkage::Intrinsic {
                    out.push(self.types.intrinsic_hidden_field(&mut self.names));
                }
                self.types.row_mut(reserved).kind = TyKind::Struct { fields: out };
                if decl.pkg != *self.own() {
                    self.types
                        .record_inst_data(reserved, entry.name.id, local_args.clone());
                }
                let chosen: &[IfaceKey] = if decl.pkg == self.owner {
                    impls.as_slice()
                } else {
                    crossable_impls.as_slice()
                };
                let closed = !key.mentions_generic_param();
                for iface in chosen {
                    let ik = match iface {
                        IfaceKey::Decl {
                            decl: d,
                            type_args: ta,
                        } => IfaceKey::Decl {
                            decl: d.clone(),
                            type_args: ta.iter().map(|k| subst.key(k)).collect(),
                        },
                    };
                    let id = self.place_iface(&ik, at)?;
                    if closed {
                        self.types.record_impl(reserved, id);
                    }
                }
                let requires = requires.clone();
                for row in &requires {
                    let bounded = subst.bound(row);
                    match bounded.bound {
                        crate::keyed::BoundTarget::Iface(ik) => {
                            self.place_iface(&ik, at)?;
                        }
                        crate::keyed::BoundTarget::Type(tk) => {
                            self.place(&tk, at)?;
                        }
                        crate::keyed::BoundTarget::Union(tks) => {
                            for tk in tks {
                                self.place(&tk, at)?;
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
            DeclSpec::Interface { .. } => {
                self.types.row_mut(reserved).kind = TyKind::Err;
            }
            DeclSpec::Alias { target } => match target {
                crate::keyed::AliasTarget::Type(t) => {
                    let tk = subst.key(t);
                    let id = self.place(&tk, at)?;
                    let kind = self.types.table().kind(id).clone();
                    self.types.row_mut(reserved).kind = kind;
                }
                crate::keyed::AliasTarget::Union(_) => {
                    self.types.row_mut(reserved).kind = TyKind::Err;
                }
            },
            _ => {
                self.types.row_mut(reserved).kind = TyKind::Err;
            }
        }
        Ok(())
    }
    pub(crate) fn place_member(
        &mut self,
        receiver: &TypeKey,
        name: &Name,
        access: &MemberAccess,
        at: ModuleFileSpan,
    ) -> Result<TypeId, PlaceError> {
        let recv = self.place(receiver, at)?;
        match self.member_ty(recv, name, access) {
            Some(key) => self.place(&key, at),
            None => {
                let what = match access {
                    MemberAccess::Field => "field",
                    MemberAccess::Method { .. } => "method",
                };
                let rn = self.ty_name(recv).text.to_string();
                let mn = name.text.to_string();
                self.err(at, format!("`{rn}` has no {what} `{mn}`"));
                Err(PlaceError::Diagnostic)
            }
        }
    }
    pub(crate) fn derived(
        &mut self,
        source: &TypeKey,
        reserved: TypeId,
        at: ModuleFileSpan,
    ) -> Result<(), PlaceError> {
        let placed = self.place(source, at)?;
        let kind = self.types.table().kind(placed).clone();
        self.types.row_mut(reserved).kind = kind;
        Ok(())
    }
    pub(crate) fn place_iface(
        &mut self,
        key: &IfaceKey,
        at: ModuleFileSpan,
    ) -> Result<u32, PlaceError> {
        if let Some(id) = self.types.lookup_iface_key(key) {
            return Ok(id);
        }
        let IfaceKey::Decl { decl, type_args } = key;
        let entry = if decl.pkg == *self.own() {
            self.build.decl(decl).cloned()
        } else {
            self.inputs
                .iface_owner_of(key)
                .and_then(|d| d.decl(decl))
                .cloned()
        }
        .ok_or(PlaceError::Diagnostic)?;
        let DeclSpec::Interface { generics, base, .. } = &entry.kind else {
            return Err(PlaceError::Diagnostic);
        };
        let place_arg = |this: &mut Compile<'_>, k: &TypeKey| -> Result<TypeId, PlaceError> {
            if k.mentions_generic_param() {
                this.intern_open_key(k)
            } else {
                this.place(k, at)
            }
        };
        let args = type_args
            .iter()
            .map(|k| place_arg(self, k))
            .collect::<Result<Vec<_>, _>>()?;
        let id = self.types.push_iface(crate::keyed::IfaceDesc {
            name: Name::new(entry.name.id, entry.name.text.clone()),
            base: match base {
                IfaceBase::Ident(n) => n.clone(),
            },
            args: args.clone(),
            generics: generics.len(),
            methods: Vec::new(),
        });
        self.types.record_iface_key(id, key.clone());
        if !key.mentions_generic_param() {
            self.types.record_iface_inst_key(key.clone(), id);
        } else {
            self.types.record_iface_inst(id, args.clone(), id);
        }
        let subst = Substitution::new(decl, generics, type_args);
        let methods = match &entry.kind {
            DeclSpec::Interface { methods, .. } => methods.clone(),
            _ => Vec::new(),
        };
        let mut desc_methods = Vec::new();
        for mkey in methods {
            let Some(m) = self.decl(&mkey).cloned() else {
                continue;
            };
            let DeclSpec::Method {
                takes_self: _,
                generics: mgen,
                params,
                ret,
                ..
            } = &m.kind
            else {
                continue;
            };
            let mut ms = subst.clone();
            ms.extend(&mkey, mgen, &[]);
            let mut ps = Vec::new();
            for p in params {
                let pk = ms.key(p);
                ps.push(place_arg(self, &pk)?);
            }
            let rk = ms.key(ret);
            let rt = place_arg(self, &rk)?;
            desc_methods.push(crate::keyed::IfaceMethod {
                name: m.name.clone(),
                params: ps,
                ret: rt,
            });
        }
        self.types.set_iface_methods(id, desc_methods);
        Ok(id)
    }
    pub(crate) fn place(
        &mut self,
        key: &TypeKey,
        at: ModuleFileSpan,
    ) -> Result<TypeId, PlaceError> {
        if key.mentions_generic_param() {
            return Err(PlaceError::OpenKey(key.clone()));
        }
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        if let Some(id) = self.types.lookup_key(key) {
            return Ok(id);
        }
        if let TypeKey::Member {
            receiver,
            name,
            access,
        } = key
        {
            return self.place_member(receiver, name, access, at);
        }
        let reserved = self.types.reserve_key(key);
        let placed: Result<(), PlaceError> = match key {
            TypeKey::Decl { decl, type_args } => {
                self.place_decl(decl, type_args, key, reserved, at)
            }
            TypeKey::Array(_)
            | TypeKey::Opt(_)
            | TypeKey::Map(_, _)
            | TypeKey::Tuple(_)
            | TypeKey::Fn { .. }
            | TypeKey::Future(_) => self.place_shape(key, reserved, at),
            TypeKey::IfaceObj(iface) => self.place_iface_obj(iface, key, reserved, at),
            TypeKey::CaptureCell { .. } => Err(PlaceError::NotPlaced),
            TypeKey::Derived {
                source,
                iface: _,
                concrete: _,
            } => self.derived(source, reserved, at),
            TypeKey::Fixed(_) => unreachable!("handled by the early Fixed return"),
            TypeKey::Member { .. } => unreachable!("handled by the early Member projection return"),
            TypeKey::GenericParam(_) => Err(PlaceError::OpenKey(key.clone())),
        };
        if placed.is_err() {
            self.types.unreserve_key(key);
        }
        placed?;
        let label = self.ty_name_key(key);
        self.types.row_mut(reserved).name = label;
        Ok(reserved)
    }
    pub(crate) fn ty_name(&self, ty: TypeId) -> Name {
        let key = self.types.key_of(ty);
        let stored = self.types.stored_labels();
        let stored_label = self.types.stored_label(ty).cloned();
        crate::keyed::label::label(
            &key,
            stored_label.as_ref(),
            &CompileLabels {
                scope: &self.scope,
                inputs: &self.inputs,
                stored: &stored,
            },
        )
    }
    pub(crate) fn ty_name_key(&self, key: &TypeKey) -> Name {
        let stored = self.types.stored_labels();
        crate::keyed::label::label(
            key,
            stored.iter().find(|(k, _)| k == key).map(|(_, n)| n),
            &CompileLabels {
                scope: &self.scope,
                inputs: &self.inputs,
                stored: &stored,
            },
        )
    }
    pub(crate) fn err(&mut self, at: ModuleFileSpan, msg: impl Into<String>) {
        let d = self.diag(at, msg);
        self.build.err_diag(self.owner.clone(), d);
    }
    pub(crate) fn diag(&self, at: ModuleFileSpan, msg: impl Into<String>) -> Diag {
        let key = if self.owner == *self.own() {
            self.scope.files().name(at.file).to_string()
        } else {
            self.inputs
                .data(&self.owner)
                .map(|d| crate::ModuleEdges::name_of(d.module_path(at.file)))
                .unwrap_or_default()
        };
        let d = Diag::new(at.span(), msg);
        if at.is_none() {
            d
        } else {
            d.in_file(key)
        }
    }
    /// Normalize a closed `TypeKey::Member` to the member's concrete
    /// result key (template IR carries member keys until substitution
    /// closes their receivers). Open member keys stay as written.
    pub(crate) fn resolve_closed_member_key(&mut self, key: &TypeKey) -> TypeKey {
        match key {
            TypeKey::Fixed(id) => TypeKey::Fixed(*id),
            TypeKey::GenericParam(g) => TypeKey::GenericParam(g.clone()),
            TypeKey::Decl { decl, type_args } => TypeKey::Decl {
                decl: decl.clone(),
                type_args: type_args
                    .iter()
                    .map(|k| self.resolve_closed_member_key(k))
                    .collect(),
            },
            TypeKey::Array(e) => TypeKey::Array(Box::new(self.resolve_closed_member_key(e))),
            TypeKey::Opt(e) => TypeKey::Opt(Box::new(self.resolve_closed_member_key(e))),
            TypeKey::Future(e) => TypeKey::Future(Box::new(self.resolve_closed_member_key(e))),
            TypeKey::Map(k, v) => TypeKey::Map(
                Box::new(self.resolve_closed_member_key(k)),
                Box::new(self.resolve_closed_member_key(v)),
            ),
            TypeKey::Tuple(ts) => TypeKey::Tuple(
                ts.iter()
                    .map(|k| self.resolve_closed_member_key(k))
                    .collect(),
            ),
            TypeKey::Fn { params, ret } => TypeKey::Fn {
                params: params
                    .iter()
                    .map(|k| self.resolve_closed_member_key(k))
                    .collect(),
                ret: Box::new(self.resolve_closed_member_key(ret)),
            },
            TypeKey::IfaceObj(i) => {
                let crate::keyed::IfaceKey::Decl { decl, type_args } = i;
                TypeKey::IfaceObj(crate::keyed::IfaceKey::Decl {
                    decl: decl.clone(),
                    type_args: type_args
                        .iter()
                        .map(|k| self.resolve_closed_member_key(k))
                        .collect(),
                })
            }
            TypeKey::CaptureCell { body, binding } => {
                let crate::keyed::BodyKey::Node { node, type_args } = body;
                TypeKey::CaptureCell {
                    body: crate::keyed::BodyKey::Node {
                        node: node.clone(),
                        type_args: type_args
                            .iter()
                            .map(|k| self.resolve_closed_member_key(k))
                            .collect(),
                    },
                    binding: *binding,
                }
            }
            TypeKey::Derived {
                source,
                iface,
                concrete,
            } => {
                let crate::keyed::IfaceKey::Decl { decl, type_args } = iface;
                TypeKey::Derived {
                    source: Box::new(self.resolve_closed_member_key(source)),
                    iface: crate::keyed::IfaceKey::Decl {
                        decl: decl.clone(),
                        type_args: type_args
                            .iter()
                            .map(|k| self.resolve_closed_member_key(k))
                            .collect(),
                    },
                    concrete: Box::new(self.resolve_closed_member_key(concrete)),
                }
            }
            TypeKey::Member {
                receiver,
                name,
                access,
            } => {
                let receiver = self.resolve_closed_member_key(receiver);
                let access = match access {
                    MemberAccess::Field => MemberAccess::Field,
                    MemberAccess::Method { type_args } => MemberAccess::Method {
                        type_args: type_args
                            .iter()
                            .map(|k| self.resolve_closed_member_key(k))
                            .collect(),
                    },
                };
                if receiver.mentions_generic_param() {
                    return TypeKey::Member {
                        receiver: Box::new(receiver),
                        name: name.clone(),
                        access,
                    };
                }
                let rt = match &receiver {
                    TypeKey::Fixed(id) => Some(*id),
                    other => self.types.lookup_key(other),
                };
                let Some(rt) = rt else {
                    return TypeKey::Member {
                        receiver: Box::new(receiver),
                        name: name.clone(),
                        access,
                    };
                };
                match self.member_ty(rt, name, &access) {
                    Some(key) => self.resolve_closed_member_key(&key),
                    None => TypeKey::Member {
                        receiver: Box::new(receiver),
                        name: name.clone(),
                        access,
                    },
                }
            }
        }
    }
    pub(crate) fn member_ty(
        &self,
        recv: TypeId,
        name: &Name,
        access: &MemberAccess,
    ) -> Option<TypeKey> {
        match access {
            MemberAccess::Method { type_args } => {
                if let Some(mk) = self.member_key(recv, name, type_args) {
                    return Some(mk.sig.ret);
                }
                self.builtin_member_ty(recv, name.id)
            }
            MemberAccess::Field => {
                let key = self.types.key_of(recv);
                if let TypeKey::Decl { decl, type_args } = &key {
                    if let Some(entry) = self.decl(decl) {
                        if let DeclSpec::Struct {
                            fields, generics, ..
                        } = &entry.kind
                        {
                            let f = fields.iter().find(|f| f.name.id == name.id)?;
                            let subst = Substitution::new(decl, generics, type_args);
                            return Some(subst.key(&f.ty));
                        }
                    }
                }
                // anonymous records (tuples) answer their numeric fields
                if let TyKind::Struct { fields } = self.types.table().kind(recv) {
                    return fields
                        .iter()
                        .find(|f| f.name.id == name.id)
                        .map(|f| self.types.key_of(f.ty));
                }
                None
            }
        }
    }
    pub(crate) fn member(
        &mut self,
        ty: TypeId,
        name: &Name,
        method_args: &[TypeKey],
    ) -> Option<MemberKey> {
        self.member_key(ty, name, method_args)
    }

    fn member_key(&self, ty: TypeId, name: &Name, method_args: &[TypeKey]) -> Option<MemberKey> {
        let recv = self.types.key_of(ty);
        let TypeKey::Decl { decl, type_args } = &recv else {
            return None;
        };
        let entry = self.decl(decl)?;
        let DeclSpec::Struct { methods, .. } = &entry.kind else {
            return None;
        };
        for mkey in methods {
            let m = self.decl(mkey)?;
            let DeclSpec::Method {
                takes_self,
                vis,
                marker,
                generics: mgen,
                params,
                ret,
                requires,
                native,
                ..
            } = &m.kind
            else {
                continue;
            };
            if m.name.id != name.id {
                continue;
            }
            // member visibility relative to the compiling owner
            let ok = match vis {
                FieldVis::Pub => true,
                FieldVis::Pkg => decl.pkg == self.owner,
                FieldVis::Private => decl.pkg == self.owner && mkey.module == self.owner_module,
            };
            if !ok {
                continue;
            }
            let owner_generics = match &entry.kind {
                DeclSpec::Struct { generics, .. } => generics.clone(),
                _ => Vec::new(),
            };
            let mut subst = Substitution::new(decl, &owner_generics, type_args);
            if method_args.len() != mgen.len() {
                return None;
            }
            subst.extend(mkey, mgen, method_args);
            let sig = MemberSig {
                generics: mgen.clone(),
                takes_self: *takes_self,
                params: params.iter().map(|k| subst.key(k)).collect(),
                ret: subst.key(ret),
                marker: marker.clone(),
                requires: requires.iter().map(|b| subst.bound(b)).collect(),
                vis: *vis,
            };
            let mut full_args = type_args.clone();
            full_args.extend(method_args.iter().cloned());
            let body = match native {
                Some(_) => Some(BodyKey::Node {
                    node: mkey.clone(),
                    type_args: Vec::new(),
                }),
                None => Some(BodyKey::Node {
                    node: mkey.clone(),
                    type_args: full_args.clone(),
                }),
            };
            return Some(MemberKey {
                owner: decl.clone(),
                member: mkey.clone(),
                receiver: recv,
                type_args: full_args,
                sig,
                body,
            });
        }
        None
    }
    pub(crate) fn template(&self, key: &NodeKey) -> Option<&Template> {
        if key.pkg == *self.own() {
            self.build.templates().iter().find(|t| &t.decl == key)
        } else {
            self.inputs.data(&key.pkg).and_then(|d| d.template(key))
        }
    }
    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&crate::keyed::DeclEntry> {
        if key.pkg == *self.own() {
            self.build.decl(key)
        } else {
            self.inputs.data(&key.pkg).and_then(|d| d.decl(key))
        }
    }
}

impl PlaceError {
    pub(crate) fn record(self, compile: &mut Compile<'_>, at: ModuleFileSpan) -> TcResult<()> {
        match self {
            PlaceError::NotPlaced => {
                compile.err(at, "the type is not placed in this compile");
                Err(())
            }
            PlaceError::OpenKey(_) => {
                compile.err(at, "an open generic key cannot be placed");
                Err(())
            }
            PlaceError::Diagnostic => Err(()),
        }
    }
}

/// The builtin member type ladder: the result key of a method on a
/// builtin receiver (`prim`, `str`, `bytes`, `[T]`, `map<K, V>`), from
/// the placed `TyKind` — the same table lowering's builtin member
/// lowering follows.
impl Compile<'_> {
    pub(crate) fn builtin_member_ty(&self, recv: TypeId, name: rut_ir::IdentId) -> Option<TypeKey> {
        use rut_ir::types::{PrimTy, TY_BOOL, TY_I32, TY_STR, TY_U32};
        let kind = self.types.table().kind(recv).clone();
        match kind {
            TyKind::Prim(p) => {
                if let Some(i) = self.scope.builtin_impl(name, recv) {
                    return Some(match i {
                        rut_ir::ops::Intrinsic::CheckedAdd
                        | rut_ir::ops::Intrinsic::CheckedSub
                        | rut_ir::ops::Intrinsic::CheckedMul => {
                            TypeKey::Tuple(vec![self.types.key_of(recv), TypeKey::Fixed(TY_BOOL)])
                        }
                        _ => self.types.key_of(recv),
                    });
                }
                if matches!(p, PrimTy::F32 | PrimTy::F64) {
                    let prim_id = if matches!(p, PrimTy::F32) {
                        rut_ir::sym::F32
                    } else {
                        rut_ir::sym::F64
                    };
                    if rut_ir::primitives::float_member(prim_id, name).is_some() {
                        return Some(self.types.key_of(recv));
                    }
                }
                None
            }
            TyKind::Array { elem } => match name {
                n if n == rut_ir::sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == rut_ir::sym::SLICE => Some(self.types.key_of(recv)),
                n if n == rut_ir::sym::PUSH => Some(TypeKey::Fixed(rut_ir::types::TY_NIL)),
                n if n == rut_ir::sym::POP => Some(self.types.key_of(elem)),
                _ => None,
            },
            TyKind::Str => match name {
                n if n == rut_ir::sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == rut_ir::sym::SLICE => Some(TypeKey::Fixed(TY_STR)),
                n if n == rut_ir::sym::CODE_AT => Some(TypeKey::Fixed(TY_U32)),
                n if n == rut_ir::sym::STARTS_WITH => Some(TypeKey::Fixed(TY_BOOL)),
                _ => None,
            },
            TyKind::Bytes => match name {
                n if n == rut_ir::sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == rut_ir::sym::SLICE => Some(TypeKey::Fixed(rut_ir::types::TY_BYTES)),
                _ => None,
            },
            TyKind::Map { val, .. } => match name {
                n if n == rut_ir::sym::LEN => Some(TypeKey::Fixed(TY_I32)),
                n if n == rut_ir::sym::GET => Some(TypeKey::Opt(Box::new(self.types.key_of(val)))),
                n if n == rut_ir::sym::PUT || n == rut_ir::sym::HAS || n == rut_ir::sym::REMOVE => {
                    Some(TypeKey::Fixed(TY_BOOL))
                }
                _ => None,
            },
            _ => None,
        }
    }
}
