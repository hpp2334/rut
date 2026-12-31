//! The declaration stage: the package's own items enter the checker's
//! tables — collection (the passes over the root items) and the member
//! walk (`members`).

use crate::pkg::Compile;
mod collect;
mod gates;
mod members;

use crate::vocab::types::*;
use rut_ast::sym;
use rut_ast::*;

use crate::filed::InFile;
use crate::module_tree::ModuleId;
use crate::session::files::ModuleFileSpan;

use crate::keyed::{DeclEntry, DeclSpec};
use crate::pkg::build::Build;
use crate::pkg::state::*;

// ---- the keyed declaration rows (`DeclEntry`/`DeclSpec`) ----

fn ir_linkage(l: rut_ast::Linkage) -> crate::vocab::Linkage {
    match l {
        rut_ast::Linkage::Plain => crate::vocab::Linkage::Plain,
        rut_ast::Linkage::Host => crate::vocab::Linkage::Host,
        rut_ast::Linkage::Intrinsic => crate::vocab::Linkage::Intrinsic,
    }
}

fn field_vis(v: Option<Vis>) -> crate::vocab::types::FieldVis {
    match v {
        Some(Vis::Pub) => crate::vocab::types::FieldVis::Pub,
        Some(Vis::Pkg) => crate::vocab::types::FieldVis::Pkg,
        _ => crate::vocab::types::FieldVis::Private,
    }
}

fn fd_vis(v: Option<Vis>) -> Vis {
    v.unwrap_or(Vis::Self_)
}

impl Compile<'_> {
    /// Reorder the built rows into the declaration order the export surface
    /// and snapshot have always carried: functions, structs with their
    /// methods, enums, interfaces with their methods, aliases, consts.
    fn order_decls(&mut self) {
        let files = self.scope.files();
        let mut order: Vec<crate::keyed::NodeKey> = Vec::new();
        for m in files.modules() {
            for &it in files.items(m) {
                if matches!(it, ItemRef::Fn(_)) {
                    let k = self.scope.node_key(m, it.any());
                    if self.build.decl(&k).is_some() {
                        order.push(k);
                    }
                }
            }
        }
        for m in files.modules() {
            for &it in files.items(m) {
                if let ItemRef::Struct(_) = it {
                    let k = self.scope.node_key(m, it.any());
                    if let Some(e) = self.build.decl(&k) {
                        order.push(k);
                        if let DeclSpec::Struct { methods, .. } = &e.kind {
                            order.extend(methods.iter().cloned());
                        }
                    }
                }
            }
        }
        for m in files.modules() {
            for &it in files.items(m) {
                if let ItemRef::Enum(_) = it {
                    let k = self.scope.node_key(m, it.any());
                    if self.build.decl(&k).is_some() {
                        order.push(k);
                    }
                }
            }
        }
        for m in files.modules() {
            for &it in files.items(m) {
                if let ItemRef::Interface(_) = it {
                    let k = self.scope.node_key(m, it.any());
                    if let Some(e) = self.build.decl(&k) {
                        order.push(k);
                        if let DeclSpec::Interface { methods, .. } = &e.kind {
                            order.extend(methods.iter().cloned());
                        }
                    }
                }
            }
        }
        for m in files.modules() {
            for &it in files.items(m) {
                if let ItemRef::Alias(_) = it {
                    let k = self.scope.node_key(m, it.any());
                    if self.build.decl(&k).is_some() {
                        order.push(k);
                    }
                }
            }
        }
        for m in files.modules() {
            for &it in files.items(m) {
                if let ItemRef::ModuleConst(_) = it {
                    let k = self.scope.node_key(m, it.any());
                    if self.build.decl(&k).is_some() {
                        order.push(k);
                    }
                }
            }
        }
        let existing: Vec<DeclEntry> = self.build.decls().to_vec();
        let mut by_key: std::collections::HashMap<crate::keyed::NodeKey, DeclEntry> =
            existing.into_iter().map(|e| (e.key.clone(), e)).collect();
        let mut ordered = Vec::with_capacity(by_key.len());
        for k in &order {
            if let Some(e) = by_key.remove(k) {
                ordered.push(e);
            }
        }
        // any row not named above (a defensive tail; normally empty)
        let mut rest: Vec<DeclEntry> = by_key.into_values().collect();
        rest.sort_by(|a, b| {
            a.key
                .module
                .0
                .cmp(&b.key.module.0)
                .then(a.key.node.idx.cmp(&b.key.node.idx))
        });
        ordered.extend(rest);
        self.build.put_decls(ordered);
    }

    fn build_consts(
        &mut self,
        consts: Vec<(crate::keyed::NodeKey, TypeId, crate::keyed::ConstValue)>,
    ) {
        for (key, ty, value) in consts {
            if self.build.decl(&key).is_some() {
                continue;
            }
            let m = key.module;
            let Some(item) = self.scope.const_item(&key) else {
                continue;
            };
            let d = item.get(self.scope.files()).clone();
            self.build.push_decl(DeclEntry {
                key: key.clone(),
                name: self.scope.ir_name(m, d.name),
                vis: d.vis(),
                gated: self
                    .scope
                    .capability(m)
                    .map(|k| crate::keyed::CapabilityKey(k.into())),
                kind: DeclSpec::Const {
                    ty: self.types.key_of(ty),
                    value,
                },
            });
        }
    }

    /// Build struct-method and interface-method rows from the base type rows
    /// collected in pass 1a.
    fn build_methods(&mut self) {
        let entries: Vec<DeclEntry> = self.build.decls().to_vec();
        for entry in &entries {
            match &entry.kind {
                DeclSpec::Struct {
                    generics,
                    linkage,
                    methods,
                    ..
                } => {
                    let linkage = *linkage;
                    let generics = generics.clone();
                    let methods = methods.clone();
                    let struct_filed = self.scope.pkg_filed_key(&entry.key);
                    let struct_env: Vec<(crate::vocab::Name, crate::vocab::types::TypeId)> =
                        generics
                            .iter()
                            .map(|g| {
                                (
                                    g.clone(),
                                    self.types
                                        .param_placeholder(struct_filed.clone(), g.clone()),
                                )
                            })
                            .collect();
                    let self_ty = if generics.is_empty() {
                        self.types.decl_ty(entry)
                    } else {
                        self.types.param_placeholder(
                            struct_filed.clone(),
                            crate::vocab::Name::new(rut_ast::sym::SELF_TY, "Self"),
                        )
                    };
                    for mkey in methods {
                        if self.build.decl(&mkey).is_some() {
                            continue;
                        }
                        let any = rut_ast::AnyHandle {
                            kind: mkey.node.kind,
                            idx: mkey.node.idx,
                        };
                        let Some(mnode) = any
                            .downcast::<rut_ast::MethodDeclNode>()
                            .map(|h| InFile::new(mkey.module, h))
                        else {
                            continue;
                        };
                        let mm = mnode.file;
                        let md = mnode.get(self.scope.files()).clone();
                        let m_generics: Vec<crate::vocab::Name> = md
                            .generics
                            .iter()
                            .map(|g| self.scope.ir_name(mm, *g))
                            .collect();
                        let mut env = struct_env.clone();
                        for g in &m_generics {
                            env.push((
                                g.clone(),
                                self.types
                                    .param_placeholder(self.scope.pkg_filed_key(&mkey), g.clone()),
                            ));
                        }
                        let self_ty_id = Some(self_ty);
                        let params = self.resolve_params(mm, &md.params, &env, self_ty_id);
                        let ret = self.resolve_ret(mm, md.ret, &env, self_ty_id);
                        let ret = if md.is_async() {
                            crate::keyed::TypeKey::Future(Box::new(ret))
                        } else {
                            ret
                        };
                        let mreq = self.bound_rows(&mkey, mm, &env, &md.bounds);
                        let native = if linkage == crate::vocab::Linkage::Intrinsic {
                            crate::keyed::IntrinsicTable::get()
                                .lookup(Some(entry.name.id), md.name.ident)
                                .map(|e| e.id)
                        } else {
                            None
                        };
                        self.build.push_decl(DeclEntry {
                            key: mkey.clone(),
                            name: self.scope.ir_name(mm, md.name),
                            vis: fd_vis(md.vis()),
                            gated: None,
                            kind: DeclSpec::Method {
                                owner: entry.key.clone(),
                                takes_self: md
                                    .params
                                    .first()
                                    .is_some_and(|p| self.scope.is_self_param(*p)),
                                vis: field_vis(md.vis().map(|v| match v {
                                    Vis::Pub => Vis::Pub,
                                    Vis::Pkg => Vis::Pkg,
                                    _ => Vis::Self_,
                                })),
                                marker: md.marker().map(|w| self.scope.ir_name(mm, w)),
                                generics: m_generics,
                                params,
                                ret,
                                requires: mreq,
                                native,
                            },
                        });
                    }
                }
                DeclSpec::Interface {
                    generics, methods, ..
                } => {
                    let generics = generics.clone();
                    let methods = methods.clone();
                    let ikey = crate::keyed::IfaceKey::Decl {
                        decl: entry.key.clone(),
                        type_args: generics
                            .iter()
                            .map(|g| {
                                crate::keyed::TypeKey::GenericParam(crate::keyed::GenericParamKey {
                                    owner: entry.key.clone(),
                                    param: g.clone(),
                                })
                            })
                            .collect(),
                    };
                    let env: Vec<(crate::vocab::Name, crate::vocab::types::TypeId)> = generics
                        .iter()
                        .map(|g| {
                            (
                                g.clone(),
                                self.types.param_placeholder(
                                    self.scope.pkg_filed_key(&entry.key),
                                    g.clone(),
                                ),
                            )
                        })
                        .collect();
                    let iface_self = {
                        let id = self.types.decl_iface_id(entry);
                        if id != u32::MAX {
                            Some(
                                crate::pkg::state::TypeComposing::iface_obj(id)
                                    .intern(&mut self.types, &mut self.names),
                            )
                        } else {
                            None
                        }
                    };
                    for mkey in methods {
                        if self.build.decl(&mkey).is_some() {
                            continue;
                        }
                        let any = rut_ast::AnyHandle {
                            kind: mkey.node.kind,
                            idx: mkey.node.idx,
                        };
                        let Some(mh) = any.downcast::<rut_ast::MethodDeclNode>() else {
                            continue;
                        };
                        let m = mkey.module;
                        let md = mh.get(self.scope.ast(m)).clone();
                        let mut params = Vec::new();
                        let mut takes_self = false;
                        for (i, p) in md.params.iter().enumerate() {
                            match *p {
                                ParamRef::SelfParam(_) if i == 0 => {
                                    takes_self = true;
                                    params.push(crate::keyed::TypeKey::IfaceObj(ikey.clone()));
                                }
                                ParamRef::SelfParam(_) => {
                                    params.push(crate::keyed::TypeKey::Fixed(
                                        crate::vocab::types::TY_ERR,
                                    ));
                                }
                                ParamRef::Param(ph) => {
                                    let ty = match ph.get(self.scope.ast(m)).ty {
                                        Some(t) => self.resolve_type(m, t, &env, iface_self),
                                        None => crate::vocab::types::TY_I32,
                                    };
                                    params.push(self.types.key_of(ty));
                                }
                                ParamRef::Error(_) => params.push(crate::keyed::TypeKey::Fixed(
                                    crate::vocab::types::TY_I32,
                                )),
                            }
                        }
                        let ret = match md.ret {
                            Some(r) if matches!(r, TyRef::Self_(_)) && iface_self.is_none() => {
                                crate::keyed::TypeKey::IfaceObj(ikey.clone())
                            }
                            Some(r) => {
                                let ty = self.resolve_type(m, r, &env, iface_self);
                                self.types.key_of(ty)
                            }
                            None => crate::keyed::TypeKey::Fixed(crate::vocab::types::TY_NIL),
                        };
                        let ret = if md.is_async() {
                            crate::keyed::TypeKey::Future(Box::new(ret))
                        } else {
                            ret
                        };
                        self.build.push_decl(DeclEntry {
                            key: mkey.clone(),
                            name: self.scope.ir_name(m, md.name),
                            vis: entry.vis,
                            gated: None,
                            kind: DeclSpec::Method {
                                owner: entry.key.clone(),
                                takes_self,
                                vis: field_vis(Some(entry.vis)),
                                marker: md.marker().map(|w| self.scope.ir_name(m, w)),
                                generics: Vec::new(),
                                params,
                                ret,
                                requires: Vec::new(),
                                native: None,
                            },
                        });
                    }
                }
                _ => {}
            }
        }
    }

    /// Build free-function rows from the source decls (after collection has
    /// recorded the name bindings and resolved nothing else).
    fn build_functions(&mut self) {
        for m in self.scope.files().modules() {
            let ast = self.scope.ast(m);
            for &it in self.scope.files().items(m) {
                let ItemRef::Fn(fh) = it else { continue };
                let key = self.scope.node_key(m, fh.any());
                if self.build.decl(&key).is_some() {
                    continue;
                }
                let fd = fh.get(ast).clone();
                let fname = self.scope.ir_name(m, fd.name);
                let generics: Vec<crate::vocab::Name> = fd
                    .generics
                    .iter()
                    .map(|g| self.scope.ir_name(m, *g))
                    .collect();
                let env: Vec<(crate::vocab::Name, crate::vocab::types::TypeId)> = generics
                    .iter()
                    .map(|g| {
                        (
                            g.clone(),
                            self.types
                                .param_placeholder(self.scope.pkg_filed_key(&key), g.clone()),
                        )
                    })
                    .collect();
                let params = self.resolve_params(m, &fd.params, &env, None);
                let linkage = ir_linkage(fd.linkage());
                let ret = self.resolve_ret(m, fd.ret, &env, None);
                // `async` is sugar over `Future<T>`: the declared signature is
                // the composed future, never a flag
                let ret = if fd.is_async() {
                    crate::keyed::TypeKey::Future(Box::new(ret))
                } else {
                    ret
                };
                let requires = self.bound_rows(&key, m, &env, &fd.bounds);
                let is_offer = fd.is_offer();
                self.build.push_decl(DeclEntry {
                    key,
                    name: fname,
                    vis: fd.vis(),
                    gated: self
                        .scope
                        .capability(m)
                        .map(|k| crate::keyed::CapabilityKey(k.into())),
                    kind: DeclSpec::Function {
                        generics,
                        params,
                        ret,
                        linkage,
                        requires,
                        offer: is_offer,
                    },
                });
            }
        }
    }

    fn bound_rows(
        &mut self,
        owner: &crate::keyed::NodeKey,
        m: ModuleId,
        env: &[(crate::vocab::Name, crate::vocab::types::TypeId)],
        bounds: &[(rut_ast::Name, TyRef)],
    ) -> Vec<crate::keyed::BoundRow> {
        let mut out = Vec::new();
        for (g, node) in bounds {
            let members = self.resolve_bound_members(InFile::new(m, *node), env);
            let mut kinds = Vec::new();
            for member in members {
                match member {
                    crate::pkg::resolve::BoundMember::Concrete(t) => {
                        let k = self.types.key_of(t);
                        if !kinds.contains(&k) {
                            kinds.push(k);
                        }
                    }
                    crate::pkg::resolve::BoundMember::Trait(id) => {
                        if let Some(k) = self.types.iface_key(id).cloned() {
                            let k = crate::keyed::TypeKey::IfaceObj(k);
                            if !kinds.contains(&k) {
                                kinds.push(k);
                            }
                        }
                    }
                }
            }
            let bound = match kinds.as_slice() {
                [one] => match one {
                    crate::keyed::TypeKey::IfaceObj(k) => {
                        crate::keyed::BoundTarget::Iface(k.clone())
                    }
                    k => crate::keyed::BoundTarget::Type(k.clone()),
                },
                [] => crate::keyed::BoundTarget::Type(crate::keyed::TypeKey::Fixed(
                    crate::vocab::types::TY_ERR,
                )),
                many => crate::keyed::BoundTarget::Union(many.to_vec()),
            };
            if let Some(n) = env
                .iter()
                .find(|(n, _)| n.id == g.ident)
                .map(|(n, _)| n.clone())
            {
                out.push(crate::keyed::BoundRow {
                    param: crate::keyed::GenericParamKey {
                        owner: owner.clone(),
                        param: n,
                    },
                    bound,
                });
            }
        }
        out
    }

    fn resolve_ret(
        &mut self,
        m: ModuleId,
        ret: Option<TyRef>,
        env: &[(crate::vocab::Name, crate::vocab::types::TypeId)],
        self_ty: Option<crate::vocab::types::TypeId>,
    ) -> crate::keyed::TypeKey {
        let ty = match ret {
            Some(r) => self.resolve_type(m, r, env, self_ty),
            None => crate::vocab::types::TY_NIL,
        };
        self.types.key_of(ty)
    }

    fn resolve_params(
        &mut self,
        m: ModuleId,
        params: &[ParamRef],
        env: &[(crate::vocab::Name, crate::vocab::types::TypeId)],
        self_ty: Option<crate::vocab::types::TypeId>,
    ) -> Vec<crate::keyed::TypeKey> {
        let mut out = Vec::new();
        for p in params {
            let ty = match *p {
                ParamRef::SelfParam(_) => self_ty.unwrap_or(crate::vocab::types::TY_ERR),
                ParamRef::Param(ph) => match ph.get(self.scope.ast(m)).ty {
                    Some(t) => self.resolve_type(m, t, env, self_ty),
                    None => crate::vocab::types::TY_I32,
                },
                ParamRef::Error(_) => crate::vocab::types::TY_I32,
            };
            out.push(self.types.key_of(ty));
        }
        out
    }
}

impl Compile<'_> {
    /// The declaration stage's one door: the scope fills (the four
    /// collection passes over the root items) and the two gates beside it
    /// run — the `offer function` crossings and the module consts' load-time
    /// law. The scope is complete when this returns (level 1's bindings
    /// were laid at bind; an `import` is a root item — the first body starts
    /// after this).
    pub(crate) fn declare_all(&mut self) -> TcResult<()> {
        if !self.check_declaration_uniqueness() {
            return Err(());
        }
        self.collect_decls();
        self.build_functions();
        self.check_offers();
        let consts = self.compile_module_consts();
        self.build_methods();
        let mut struct_names = Vec::new();
        for m in self.scope.files().modules() {
            let ast = self.scope.ast(m);
            for &it in self.scope.files().items(m) {
                if let ItemRef::Struct(h) = it {
                    struct_names.push((m, h.get(ast).name.ident));
                }
            }
        }
        for (m, name) in struct_names {
            self.validate_data_members(m, name);
        }
        self.build_consts(consts);
        self.order_decls();
        Ok(())
    }
}
