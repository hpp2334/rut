//! The crossing context and placement of keys into the compile's table.

use rut_ast::lexer::diag::Diag;
use rut_ir::types::{FieldInfo, FieldVis, TyKind, TypeId};
use rut_ir::{sym, IdentId, Interner, Name};

use crate::graph::CompileInputs;
use crate::identity::Spec;
use crate::keyed::{
    BodyKey, DeclSpec, IfaceBase, IfaceKey, MemberAccess, MemberKey, MemberSig, NodeKey,
    PlaceError, Template, TypeKey,
};
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::label::CompileLabels;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;
use crate::pkg::templates::{intern_open_key, Substitution};
use crate::session::files::ModuleFileSpan;

/// The crossing context: an open handle every stage constructs.
pub(crate) struct PlaceCtx<'a, 'g> {
    pub(crate) inputs: &'g CompileInputs<'a>,
    pub(crate) scope: &'g PkgScope<'a>,
    pub(crate) types: &'g mut Types,
    pub(crate) names: &'g mut Interner,
    pub(crate) pkg: Spec,
    pub(crate) owner: Spec,
    pub(crate) owner_module: ModuleId,
    pub(crate) body: Option<BodyKey>,
    pub(crate) hosts: &'g mut crate::host::HostRows,
    pub(crate) build: &'g mut Build<'a>,
}

impl PlaceCtx<'_, '_> {
    pub(crate) fn for_package<'a, 'g>(
        inputs: &'g CompileInputs<'a>,
        scope: &'g PkgScope<'a>,
        types: &'g mut Types,
        names: &'g mut Interner,
        hosts: &'g mut crate::host::HostRows,
        build: &'g mut Build<'a>,
    ) -> PlaceCtx<'a, 'g> {
        PlaceCtx {
            inputs,
            scope,
            types,
            names,
            pkg: scope.own_spec().clone(),
            owner: scope.own_spec().clone(),
            owner_module: ModuleId::ROOT,
            body: None,
            hosts,
            build,
        }
    }

    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&crate::keyed::DeclEntry> {
        if key.pkg == self.pkg {
            self.build.decl(key)
        } else {
            self.inputs.data(&key.pkg).and_then(|d| d.decl(key))
        }
    }

    pub(crate) fn template(&self, key: &NodeKey) -> Option<&Template> {
        if key.pkg == self.pkg {
            self.build.templates().iter().find(|t| &t.decl == key)
        } else {
            self.inputs.data(&key.pkg).and_then(|d| d.template(key))
        }
    }

    pub(crate) fn decl_facts(&self, key: &NodeKey) -> Option<crate::graph::DeclFacts> {
        let d = self.decl(key)?;
        match &d.kind {
            DeclSpec::Function {
                params,
                ret,
                is_async,
                linkage,
                generics,
                ..
            } => Some(crate::graph::DeclFacts {
                is_async: *is_async,
                linkage: *linkage,
                type_params: generics.len(),
                params: params.clone(),
                ret: ret.clone(),
                gated: d.gated.clone(),
                marker: None,
            }),
            DeclSpec::Method {
                params,
                ret,
                is_async,
                marker,
                generics,
                ..
            } => Some(crate::graph::DeclFacts {
                is_async: *is_async,
                linkage: rut_ir::program::Linkage::Plain,
                type_params: generics.len(),
                params: params.clone(),
                ret: ret.clone(),
                gated: d.gated.clone(),
                marker: marker.clone(),
            }),
            DeclSpec::Const { ty, .. } => Some(crate::graph::DeclFacts {
                is_async: false,
                linkage: rut_ir::program::Linkage::Plain,
                type_params: 0,
                params: Vec::new(),
                ret: ty.clone(),
                gated: d.gated.clone(),
                marker: None,
            }),
            _ => None,
        }
    }

    pub(crate) fn registration(&self, key: &BodyKey) -> Option<Box<str>> {
        if let Some(pkg) = match key {
            BodyKey::Node { node, .. } => Some(&node.pkg),
            BodyKey::HostFamily { of, .. } => Some(&of.pkg),
            BodyKey::EngineNative(_) => None,
        } {
            if let Some(data) = self.inputs.data(pkg) {
                if let Some(r) = data.registration(key) {
                    return Some(r);
                }
            } else if *pkg == self.pkg {
                // own package: derive from the declaration row
                if let BodyKey::Node { node, .. } = key {
                    if let Some(d) = self.build.decl(node) {
                        let module = self
                            .inputs
                            .imports
                            .source_leaves()
                            .next()
                            .map(|_| "")
                            .unwrap_or("");
                        let _ = module;
                        return Some(crate::keyed::label::registration_string(
                            &node.pkg,
                            &self.module_path_of(node.module),
                            &d.name.text,
                            None,
                        ));
                    }
                }
            }
        }
        match key {
            BodyKey::EngineNative(id) => {
                let e = crate::keyed::NativeTable::get().entry(*id)?;
                Some(format!("builtin::{}", e.host).into())
            }
            BodyKey::HostFamily { of, family } => {
                let d = self.decl(of)?;
                let suffix = match family {
                    crate::keyed::HostAsyncPart::Start => "__start",
                    crate::keyed::HostAsyncPart::Yield => "__yield",
                    crate::keyed::HostAsyncPart::Take => "__take",
                    crate::keyed::HostAsyncPart::Cancel => "__cancel",
                };
                Some(crate::keyed::label::registration_string(
                    &of.pkg,
                    &self.module_path_of(of.module),
                    &d.name.text,
                    Some(suffix),
                ))
            }
            BodyKey::Node { node, .. } => {
                let d = self.decl(node)?;
                if matches!(
                    d.kind,
                    DeclSpec::Function {
                        linkage: rut_ir::program::Linkage::Intrinsic,
                        ..
                    }
                ) && node.pkg.pkg() == sym::ENGINE_PKG
                    && d.name.text.starts_with("reflect_")
                {
                    return Some(format!("builtin::{}", d.name.text).into());
                }
                Some(crate::keyed::label::registration_string(
                    &node.pkg,
                    &self.module_path_of(node.module),
                    &d.name.text,
                    None,
                ))
            }
        }
    }

    fn module_path_of(&self, m: ModuleId) -> String {
        if let Some(d) = self.inputs.data(&self.pkg) {
            if !d.module_path(m).is_empty() {
                return d.module_path(m).to_string();
            }
        }
        if let Some(d) = self.inputs.data(&self.owner) {
            if !d.module_path(m).is_empty() {
                return d.module_path(m).to_string();
            }
        }
        self.scope.files().name(m).to_string()
    }

    pub(crate) fn body_key(&self, decl: &NodeKey) -> BodyKey {
        if let Some(d) = self.decl(decl) {
            if let DeclSpec::Method {
                native: Some(id), ..
            } = &d.kind
            {
                return BodyKey::EngineNative(*id);
            }
        }
        if decl.pkg != self.pkg {
            if let Some(data) = self.inputs.data(&decl.pkg) {
                return data.body_key_of(decl);
            }
        }
        BodyKey::Node {
            node: decl.clone(),
            type_args: Vec::new(),
        }
    }

    fn member_key(&self, ty: TypeId, name: IdentId, method_args: &[TypeKey]) -> Option<MemberKey> {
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
                is_async,
                requires,
                native,
                ..
            } = &m.kind
            else {
                continue;
            };
            if m.name.id != name {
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
                is_async: *is_async,
                marker: marker.clone(),
                requires: requires.iter().map(|b| subst.bound(b)).collect(),
                vis: *vis,
            };
            let mut full_args = type_args.clone();
            full_args.extend(method_args.iter().cloned());
            let body = match native {
                Some(id) => Some(BodyKey::EngineNative(*id)),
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

    pub(crate) fn member(
        &mut self,
        ty: TypeId,
        name: IdentId,
        method_args: &[TypeKey],
    ) -> Option<MemberKey> {
        self.member_key(ty, name, method_args)
    }

    pub(crate) fn member_ty(
        &self,
        recv: TypeId,
        name: IdentId,
        access: &MemberAccess,
    ) -> Option<TypeKey> {
        match access {
            MemberAccess::Method { type_args } => {
                if let Some(mk) = self.member_key(recv, name, type_args) {
                    return Some(mk.sig.ret);
                }
                super::call::builtin_member_ty(self.scope, self.types, recv, name)
            }
            MemberAccess::Field => {
                let key = self.types.key_of(recv);
                if let TypeKey::Decl { decl, type_args } = &key {
                    if let Some(entry) = self.decl(decl) {
                        if let DeclSpec::Struct {
                            fields, generics, ..
                        } = &entry.kind
                        {
                            let f = fields.iter().find(|f| f.name.id == name)?;
                            let subst = Substitution::new(decl, generics, type_args);
                            return Some(subst.key(&f.ty));
                        }
                    }
                }
                // anonymous records (tuples) answer their numeric fields
                if let TyKind::Struct { fields } = self.types.table().kind(recv) {
                    return fields
                        .iter()
                        .find(|f| f.name.id == name)
                        .map(|f| self.types.key_of(f.ty));
                }
                None
            }
        }
    }

    pub(crate) fn diag(&self, at: ModuleFileSpan, msg: impl Into<String>) -> Diag {
        let key = if self.owner == self.pkg {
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

    pub(crate) fn err(&mut self, at: ModuleFileSpan, msg: impl Into<String>) {
        let d = self.diag(at, msg);
        self.build.err_diag(self.owner.clone(), d);
    }

    pub(crate) fn ty_name_key(&self, key: &TypeKey) -> Name {
        let stored = self.types.stored_labels();
        crate::keyed::label::label(
            key,
            stored.iter().find(|(k, _)| k == key).map(|(_, n)| n),
            &CompileLabels {
                scope: self.scope,
                inputs: self.inputs,
                stored: &stored,
            },
        )
    }

    pub(crate) fn ty_name(&self, ty: TypeId) -> Name {
        let key = self.types.key_of(ty);
        let stored = self.types.stored_labels();
        let stored_label = self.types.stored_label(ty).cloned();
        crate::keyed::label::label(
            &key,
            stored_label.as_ref(),
            &CompileLabels {
                scope: self.scope,
                inputs: self.inputs,
                stored: &stored,
            },
        )
    }
}

impl Types {
    pub(crate) fn place(
        ctx: &mut PlaceCtx<'_, '_>,
        key: &TypeKey,
        at: ModuleFileSpan,
    ) -> Result<TypeId, PlaceError> {
        if key.mentions_generic_param() {
            return Err(PlaceError::OpenKey(key.clone()));
        }
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        if let Some(id) = ctx.types.lookup_key(key) {
            return Ok(id);
        }
        if let TypeKey::Member {
            receiver,
            name,
            access,
        } = key
        {
            return place_member(ctx, receiver, *name, access, at);
        }
        let reserved = ctx.types.reserve_key(key);
        let placed: Result<(), PlaceError> = match key {
            TypeKey::Decl { decl, type_args } => {
                place_decl(ctx, decl, type_args, key, reserved, at)
            }
            TypeKey::Array(_)
            | TypeKey::Opt(_)
            | TypeKey::Map(_, _)
            | TypeKey::Tuple(_)
            | TypeKey::Fn { .. }
            | TypeKey::Future(_) => place_shape(ctx, key, reserved, at),
            TypeKey::IfaceObj(iface) => place_iface_obj(ctx, iface, key, reserved, at),
            TypeKey::CaptureCell { .. } => Err(PlaceError::NotPlaced),
            TypeKey::Derived {
                source,
                iface,
                concrete,
            } => Types::derived(ctx, source, iface, concrete, reserved, at),
            TypeKey::Fixed(_) => unreachable!("handled by the early Fixed return"),
            TypeKey::Member { .. } => unreachable!("handled by the early Member projection return"),
            TypeKey::GenericParam(_) => Err(PlaceError::OpenKey(key.clone())),
        };
        if placed.is_err() {
            ctx.types.unreserve_key(key);
        }
        placed?;
        let label = ctx.ty_name_key(key);
        ctx.types.row_mut(reserved).name = label;
        Ok(reserved)
    }

    pub(crate) fn place_iface(
        ctx: &mut PlaceCtx<'_, '_>,
        key: &IfaceKey,
        at: ModuleFileSpan,
    ) -> Result<u32, PlaceError> {
        if let Some(id) = ctx.types.lookup_iface_key(key) {
            return Ok(id);
        }
        let IfaceKey::Decl { decl, type_args } = key;
        let entry = if decl.pkg == ctx.pkg {
            ctx.build.decl(decl).cloned()
        } else {
            ctx.inputs
                .iface_owner_of(key)
                .and_then(|d| d.decl(decl))
                .cloned()
        }
        .ok_or(PlaceError::Diagnostic)?;
        let DeclSpec::Interface { generics, base, .. } = &entry.kind else {
            return Err(PlaceError::Diagnostic);
        };
        let place_arg = |ctx: &mut PlaceCtx<'_, '_>, k: &TypeKey| -> Result<TypeId, PlaceError> {
            if k.mentions_generic_param() {
                intern_open_key(ctx, k)
            } else {
                Types::place(ctx, k, at)
            }
        };
        let args = type_args
            .iter()
            .map(|k| place_arg(ctx, k))
            .collect::<Result<Vec<_>, _>>()?;
        let id = ctx.types.push_iface(rut_ir::program::IfaceDesc {
            name: Name::new(entry.name.id, entry.name.text.clone()),
            base: match base {
                IfaceBase::Ident(id) => *id,
            },
            args: args.clone(),
            generics: generics.len(),
            methods: Vec::new(),
        });
        ctx.types.record_iface_key(id, key.clone());
        if !key.mentions_generic_param() {
            ctx.types.record_iface_inst_key(key.clone(), id);
        }
        let subst = Substitution::new(decl, generics, type_args);
        let methods = match &entry.kind {
            DeclSpec::Interface { methods, .. } => methods.clone(),
            _ => Vec::new(),
        };
        let mut desc_methods = Vec::new();
        for mkey in methods {
            let Some(m) = ctx.decl(&mkey).cloned() else {
                continue;
            };
            let DeclSpec::Method {
                takes_self,
                generics: mgen,
                params,
                ret,
                is_async,
                ..
            } = &m.kind
            else {
                continue;
            };
            let mut ms = subst.clone();
            ms.extend(&mkey, mgen, &[]);
            let _ = takes_self;
            let mut ps = Vec::new();
            for p in params {
                let pk = ms.key(p);
                ps.push(place_arg(ctx, &pk)?);
            }
            let rk = ms.key(ret);
            let rt = place_arg(ctx, &rk)?;
            desc_methods.push(rut_ir::program::IfaceMethod {
                name: m.name.clone(),
                params: ps,
                ret: rt,
                is_async: *is_async,
            });
        }
        ctx.types.set_iface_methods(id, desc_methods);
        Ok(id)
    }

    pub(crate) fn derived(
        ctx: &mut PlaceCtx<'_, '_>,
        source: &TypeKey,
        iface: &IfaceKey,
        concrete: &TypeKey,
        reserved: TypeId,
        at: ModuleFileSpan,
    ) -> Result<(), PlaceError> {
        let placed = Types::place(ctx, source, at)?;
        let kind = ctx.types.table().kind(placed).clone();
        ctx.types.row_mut(reserved).kind = kind;
        let _ = (iface, concrete);
        Ok(())
    }

    pub(crate) fn reserve_key(&mut self, key: &TypeKey) -> TypeId {
        let label = Name::new(rut_ir::sym::ERR, "?");
        self.push_row(TyKind::Err, key.clone(), label)
    }

    pub(crate) fn unreserve_key(&mut self, key: &TypeKey) {
        self.forget_key(key);
    }
}

pub(crate) fn place_member(
    ctx: &mut PlaceCtx<'_, '_>,
    receiver: &TypeKey,
    name: IdentId,
    access: &MemberAccess,
    at: ModuleFileSpan,
) -> Result<TypeId, PlaceError> {
    let recv = Types::place(ctx, receiver, at)?;
    match ctx.member_ty(recv, name, access) {
        Some(key) => Types::place(ctx, &key, at),
        None => {
            let what = match access {
                MemberAccess::Field => "field",
                MemberAccess::Method { .. } => "method",
            };
            let rn = ctx.ty_name(recv).text.to_string();
            let mn = super::call::member_name_text(ctx.scope, ctx.inputs, ctx.build, name);
            ctx.err(at, format!("`{rn}` has no {what} `{mn}`"));
            Err(PlaceError::Diagnostic)
        }
    }
}

pub(crate) fn place_decl(
    ctx: &mut PlaceCtx<'_, '_>,
    decl: &NodeKey,
    type_args: &[TypeKey],
    key: &TypeKey,
    reserved: TypeId,
    at: ModuleFileSpan,
) -> Result<(), PlaceError> {
    let entry = if decl.pkg == ctx.pkg {
        ctx.build.decl(decl).cloned()
    } else {
        ctx.inputs.owner_of(key).and_then(|d| d.decl(decl)).cloned()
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
        .map(|t| Types::place(ctx, t, at))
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
                let ty = Types::place(ctx, &fk, at)?;
                out.push(FieldInfo {
                    name: f.name.clone(),
                    ty,
                    vis: f.vis,
                    is_const: f.is_const,
                });
            }
            if *linkage == rut_ir::program::Linkage::Intrinsic {
                out.push(ctx.types.intrinsic_hidden_field(ctx.names));
            }
            ctx.types.row_mut(reserved).kind = TyKind::Struct { fields: out };
            if decl.pkg != ctx.pkg {
                ctx.types
                    .record_inst_data(reserved, entry.name.id, local_args.clone());
            }
            let chosen: &[IfaceKey] = if decl.pkg == ctx.owner {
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
                let id = Types::place_iface(ctx, &ik, at)?;
                if closed {
                    ctx.types.record_impl(reserved, id);
                }
            }
            let requires = requires.clone();
            for row in &requires {
                let bounded = subst.bound(row);
                match bounded.bound {
                    crate::keyed::BoundTarget::Iface(ik) => {
                        Types::place_iface(ctx, &ik, at)?;
                    }
                    crate::keyed::BoundTarget::Type(tk) => {
                        Types::place(ctx, &tk, at)?;
                    }
                    crate::keyed::BoundTarget::Union(tks) => {
                        for tk in tks {
                            Types::place(ctx, &tk, at)?;
                        }
                    }
                }
            }
        }
        DeclSpec::Enum { members, .. } => {
            ctx.types.row_mut(reserved).kind = TyKind::Enum {
                members: members.clone(),
            };
        }
        DeclSpec::Interface { .. } => {
            ctx.types.row_mut(reserved).kind = TyKind::Err;
        }
        DeclSpec::Alias { target } => match target {
            crate::keyed::AliasTarget::Type(t) => {
                let tk = subst.key(t);
                let id = Types::place(ctx, &tk, at)?;
                let kind = ctx.types.table().kind(id).clone();
                ctx.types.row_mut(reserved).kind = kind;
            }
            crate::keyed::AliasTarget::Union(_) => {
                ctx.types.row_mut(reserved).kind = TyKind::Err;
            }
        },
        _ => {
            ctx.types.row_mut(reserved).kind = TyKind::Err;
        }
    }
    Ok(())
}

pub(crate) fn place_shape(
    ctx: &mut PlaceCtx<'_, '_>,
    key: &TypeKey,
    reserved: TypeId,
    at: ModuleFileSpan,
) -> Result<(), PlaceError> {
    use crate::pkg::state::TypeComposing;
    let composed = match key {
        TypeKey::Array(elem) => {
            let elem = Types::place(ctx, elem, at)?;
            TypeComposing::array(elem)
        }
        TypeKey::Opt(elem) => {
            let elem = Types::place(ctx, elem, at)?;
            TypeComposing::opt(elem)
        }
        TypeKey::Map(k, v) => {
            let k = Types::place(ctx, k, at)?;
            let v = Types::place(ctx, v, at)?;
            TypeComposing::map(k, v)
        }
        TypeKey::Tuple(ts) => {
            let elems: Vec<TypeId> = ts
                .iter()
                .map(|t| Types::place(ctx, t, at))
                .collect::<Result<_, _>>()?;
            TypeComposing::tuple(elems)
        }
        TypeKey::Fn { params, ret } => {
            let ps: Vec<TypeId> = params
                .iter()
                .map(|t| Types::place(ctx, t, at))
                .collect::<Result<_, _>>()?;
            let r = Types::place(ctx, ret, at)?;
            TypeComposing::fn_(ps, r)
        }
        TypeKey::Future(elem) => {
            let elem = Types::place(ctx, elem, at)?;
            TypeComposing::future(elem)
        }
        _ => {
            ctx.types.row_mut(reserved).kind = TyKind::Err;
            return Ok(());
        }
    };
    let id = composed.intern(ctx.types, ctx.names);
    if id != reserved {
        let kind = ctx.types.table().kind(id).clone();
        ctx.types.row_mut(reserved).kind = kind;
    }
    Ok(())
}

pub(crate) fn place_iface_obj(
    ctx: &mut PlaceCtx<'_, '_>,
    iface: &IfaceKey,
    _key: &TypeKey,
    reserved: TypeId,
    at: ModuleFileSpan,
) -> Result<(), PlaceError> {
    let id = Types::place_iface(ctx, iface, at)?;
    let desc = ctx.types.ifaces().get(id as usize).cloned();
    if let Some(d) = desc {
        ctx.types.row_mut(reserved).kind = TyKind::IfaceObj {
            iface_id: id,
            base: d.base,
            args: d.args,
        };
    }
    Ok(())
}
