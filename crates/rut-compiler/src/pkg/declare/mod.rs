//! The declaration stage: the package's own items enter the checker's
//! tables — collection (the passes over the root items) and the member
//! walk (`members`).

mod collect;
mod gates;
mod members;

use rut_ast::*;
use rut_ir::sym;
use rut_ir::types::*;

use crate::filed::InFile;
use crate::module_tree::ModuleId;
use crate::session::files::ModuleFileSpan;

use crate::keyed::{DeclEntry, DeclSpec};
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::session::Pkg;
use rut_ir::Interner;
// `BodySpec` — the checker's instantiation record; named explicitly so it
// outranks `rut_ir::types::BodySpec` (both globs export a name of the spelling)
use crate::pkg::state::TypeAsker;
use crate::pkg::state::*;

/// The declaration stage's one door: the scope fills (the four
/// collection passes over the root items) and the two gates beside it
/// run — the `offer function` crossings and the module consts' load-time
/// law. The scope is complete when this returns (level 1's bindings
/// were laid at bind; an `import` is a root item — the first body starts
/// after this).
pub(crate) fn all(
    _pkg: &Pkg,
    names: &mut Interner,
    emit: &mut dyn TypeAsker,
    scope: &mut PkgScope<'_>,
    types: &mut Types,
    build: &mut Build<'_>,
) -> TcResult<()> {
    scope.collect(names, emit, types, build);
    build_functions(scope, names, emit, types, build);
    scope.check_offers(names, emit, types, build);
    let consts = scope.compile_module_consts(names, emit, types, build);
    build_methods(scope, names, emit, types, build);
    build_consts(scope, types, build, consts);
    order_decls(scope, build);
    Ok(())
}

// ---- the keyed declaration rows (`DeclEntry`/`DeclSpec`) ----

fn ir_linkage(l: rut_ast::Linkage) -> rut_ir::program::Linkage {
    match l {
        rut_ast::Linkage::Plain => rut_ir::program::Linkage::Plain,
        rut_ast::Linkage::Host => rut_ir::program::Linkage::Host,
        rut_ast::Linkage::Intrinsic => rut_ir::program::Linkage::Intrinsic,
    }
}

fn field_vis(v: Option<Vis>) -> rut_ir::types::FieldVis {
    match v {
        Some(Vis::Pub) => rut_ir::types::FieldVis::Pub,
        Some(Vis::Pkg) => rut_ir::types::FieldVis::Pkg,
        _ => rut_ir::types::FieldVis::Private,
    }
}

#[allow(clippy::too_many_arguments)] // declaration context: scope, names, ask, types, build, module, env, self
fn resolve_params(
    scope: &PkgScope<'_>,
    names: &mut Interner,
    ask: &mut dyn TypeAsker,
    types: &mut Types,
    build: &mut Build<'_>,
    m: ModuleId,
    params: &[ParamRef],
    env: &[(rut_ir::Name, rut_ir::types::TypeId)],
    self_ty: Option<rut_ir::types::TypeId>,
) -> Vec<crate::keyed::TypeKey> {
    let mut out = Vec::new();
    for p in params {
        let ty = match *p {
            ParamRef::SelfParam(_) => self_ty.unwrap_or(rut_ir::types::TY_ERR),
            ParamRef::Param(ph) => match ph.get(scope.ast(m)).ty {
                Some(t) => types.resolve(build, scope, names, ask, m, t, env, self_ty),
                None => rut_ir::types::TY_I32,
            },
            ParamRef::Error(_) => rut_ir::types::TY_I32,
        };
        out.push(types.key_of(ty));
    }
    out
}

#[allow(clippy::too_many_arguments)] // declaration context: scope, names, ask, types, build, module, env, self
fn resolve_ret(
    scope: &PkgScope<'_>,
    names: &mut Interner,
    ask: &mut dyn TypeAsker,
    types: &mut Types,
    build: &mut Build<'_>,
    m: ModuleId,
    ret: Option<TyRef>,
    env: &[(rut_ir::Name, rut_ir::types::TypeId)],
    self_ty: Option<rut_ir::types::TypeId>,
) -> crate::keyed::TypeKey {
    let ty = match ret {
        Some(r) => types.resolve(build, scope, names, ask, m, r, env, self_ty),
        None => rut_ir::types::TY_NIL,
    };
    types.key_of(ty)
}

#[allow(clippy::too_many_arguments)] // declaration context: scope, names, ask, types, build, owner, module, env, bounds
fn bound_rows(
    scope: &PkgScope<'_>,
    names: &mut Interner,
    ask: &mut dyn TypeAsker,
    types: &mut Types,
    build: &mut Build<'_>,
    owner: &crate::keyed::NodeKey,
    m: ModuleId,
    env: &[(rut_ir::Name, rut_ir::types::TypeId)],
    bounds: &[(rut_ast::Name, TyRef)],
) -> Vec<crate::keyed::BoundRow> {
    let mut out = Vec::new();
    for (g, node) in bounds {
        let members =
            types.resolve_bound_members(scope, build, names, ask, InFile::new(m, *node), env);
        let mut kinds = Vec::new();
        for member in members {
            match member {
                crate::pkg::resolve::BoundMember::Concrete(t) => {
                    let k = types.key_of(t);
                    if !kinds.contains(&k) {
                        kinds.push(k);
                    }
                }
                crate::pkg::resolve::BoundMember::Trait(id) => {
                    if let Some(k) = types.iface_key(id).cloned() {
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
                crate::keyed::TypeKey::IfaceObj(k) => crate::keyed::BoundTarget::Iface(k.clone()),
                k => crate::keyed::BoundTarget::Type(k.clone()),
            },
            [] => {
                crate::keyed::BoundTarget::Type(crate::keyed::TypeKey::Fixed(rut_ir::types::TY_ERR))
            }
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

/// Build free-function rows from the source decls (after collection has
/// recorded the name bindings and resolved nothing else).
fn build_functions(
    scope: &PkgScope<'_>,
    names: &mut Interner,
    ask: &mut dyn TypeAsker,
    types: &mut Types,
    build: &mut Build<'_>,
) {
    for m in scope.files().modules() {
        let ast = scope.ast(m);
        for &it in scope.files().items(m) {
            let ItemRef::Fn(fh) = it else { continue };
            let key = scope.node_key(m, fh.any());
            if build.decl(&key).is_some() {
                continue;
            }
            let fd = fh.get(ast).clone();
            let fname = scope.ir_name(m, fd.name);
            let generics: Vec<rut_ir::Name> =
                fd.generics.iter().map(|g| scope.ir_name(m, *g)).collect();
            let env: Vec<(rut_ir::Name, rut_ir::types::TypeId)> = generics
                .iter()
                .map(|g| {
                    (
                        g.clone(),
                        types.param_placeholder(scope.pkg_filed_key(&key), g.clone()),
                    )
                })
                .collect();
            let params = resolve_params(scope, names, ask, types, build, m, &fd.params, &env, None);
            let linkage = ir_linkage(fd.linkage());
            let ret = resolve_ret(scope, names, ask, types, build, m, fd.ret, &env, None);
            // `async` is sugar over `Future<T>`: the declared signature is
            // the composed future, never a flag
            let ret = if fd.is_async() {
                crate::keyed::TypeKey::Future(Box::new(ret))
            } else {
                ret
            };
            let requires = bound_rows(scope, names, ask, types, build, &key, m, &env, &fd.bounds);
            let is_offer = fd.is_offer();
            build.push_decl(DeclEntry {
                key,
                name: fname,
                vis: fd.vis(),
                gated: scope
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

/// Build struct-method and interface-method rows from the base type rows
/// collected in pass 1a.
fn build_methods(
    scope: &PkgScope<'_>,
    names: &mut Interner,
    ask: &mut dyn TypeAsker,
    types: &mut Types,
    build: &mut Build<'_>,
) {
    let entries: Vec<DeclEntry> = build.decls().to_vec();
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
                let struct_filed = scope.pkg_filed_key(&entry.key);
                let struct_env: Vec<(rut_ir::Name, rut_ir::types::TypeId)> = generics
                    .iter()
                    .map(|g| {
                        (
                            g.clone(),
                            types.param_placeholder(struct_filed.clone(), g.clone()),
                        )
                    })
                    .collect();
                let self_ty = if generics.is_empty() {
                    types.decl_ty(entry)
                } else {
                    types.param_placeholder(
                        struct_filed.clone(),
                        rut_ir::Name::new(rut_ir::sym::SELF_TY, "Self"),
                    )
                };
                for mkey in methods {
                    if build.decl(&mkey).is_some() {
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
                    let md = mnode.get(scope.files()).clone();
                    let m_generics: Vec<rut_ir::Name> =
                        md.generics.iter().map(|g| scope.ir_name(mm, *g)).collect();
                    let mut env = struct_env.clone();
                    for g in &m_generics {
                        env.push((
                            g.clone(),
                            types.param_placeholder(scope.pkg_filed_key(&mkey), g.clone()),
                        ));
                    }
                    let self_ty_id = Some(self_ty);
                    let params = resolve_params(
                        scope, names, ask, types, build, mm, &md.params, &env, self_ty_id,
                    );
                    let ret = resolve_ret(
                        scope, names, ask, types, build, mm, md.ret, &env, self_ty_id,
                    );
                    let ret = if md.is_async() {
                        crate::keyed::TypeKey::Future(Box::new(ret))
                    } else {
                        ret
                    };
                    let mreq =
                        bound_rows(scope, names, ask, types, build, &mkey, mm, &env, &md.bounds);
                    let native = if linkage == rut_ir::program::Linkage::Intrinsic {
                        crate::keyed::NativeTable::get()
                            .lookup(Some(entry.name.id), md.name.ident)
                            .map(|e| e.id)
                    } else {
                        None
                    };
                    build.push_decl(DeclEntry {
                        key: mkey.clone(),
                        name: scope.ir_name(mm, md.name),
                        vis: fd_vis(md.vis()),
                        gated: None,
                        kind: DeclSpec::Method {
                            owner: entry.key.clone(),
                            takes_self: md.params.first().is_some_and(|p| scope.is_self_param(*p)),
                            vis: field_vis(md.vis().map(|v| match v {
                                Vis::Pub => Vis::Pub,
                                Vis::Pkg => Vis::Pkg,
                                _ => Vis::Self_,
                            })),
                            marker: md.marker().map(|w| scope.ir_name(mm, w)),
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
                let env: Vec<(rut_ir::Name, rut_ir::types::TypeId)> = generics
                    .iter()
                    .map(|g| {
                        (
                            g.clone(),
                            types.param_placeholder(scope.pkg_filed_key(&entry.key), g.clone()),
                        )
                    })
                    .collect();
                let iface_self = {
                    let id = types.decl_iface_id(entry);
                    if id != u32::MAX {
                        Some(crate::pkg::state::TypeComposing::iface_obj(id).intern(types, names))
                    } else {
                        None
                    }
                };
                for mkey in methods {
                    if build.decl(&mkey).is_some() {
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
                    let md = mh.get(scope.ast(m)).clone();
                    let mut params = Vec::new();
                    let mut takes_self = false;
                    for (i, p) in md.params.iter().enumerate() {
                        match *p {
                            ParamRef::SelfParam(_) if i == 0 => {
                                takes_self = true;
                                params.push(crate::keyed::TypeKey::IfaceObj(ikey.clone()));
                            }
                            ParamRef::SelfParam(_) => {
                                params.push(crate::keyed::TypeKey::Fixed(rut_ir::types::TY_ERR));
                            }
                            ParamRef::Param(ph) => {
                                let ty = match ph.get(scope.ast(m)).ty {
                                    Some(t) => types
                                        .resolve(build, scope, names, ask, m, t, &env, iface_self),
                                    None => rut_ir::types::TY_I32,
                                };
                                params.push(types.key_of(ty));
                            }
                            ParamRef::Error(_) => {
                                params.push(crate::keyed::TypeKey::Fixed(rut_ir::types::TY_I32))
                            }
                        }
                    }
                    let ret = match md.ret {
                        Some(r) if matches!(r, TyRef::Self_(_)) && iface_self.is_none() => {
                            crate::keyed::TypeKey::IfaceObj(ikey.clone())
                        }
                        Some(r) => {
                            let ty =
                                types.resolve(build, scope, names, ask, m, r, &env, iface_self);
                            types.key_of(ty)
                        }
                        None => crate::keyed::TypeKey::Fixed(rut_ir::types::TY_NIL),
                    };
                    let ret = if md.is_async() {
                        crate::keyed::TypeKey::Future(Box::new(ret))
                    } else {
                        ret
                    };
                    build.push_decl(DeclEntry {
                        key: mkey.clone(),
                        name: scope.ir_name(m, md.name),
                        vis: entry.vis,
                        gated: None,
                        kind: DeclSpec::Method {
                            owner: entry.key.clone(),
                            takes_self,
                            vis: field_vis(Some(entry.vis)),
                            marker: md.marker().map(|w| scope.ir_name(m, w)),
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

fn build_consts(
    scope: &PkgScope<'_>,
    types: &mut Types,
    build: &mut Build<'_>,
    consts: Vec<(crate::keyed::NodeKey, TypeId, crate::keyed::ConstValue)>,
) {
    for (key, ty, value) in consts {
        if build.decl(&key).is_some() {
            continue;
        }
        let m = key.module;
        let Some(item) = scope.const_item(&key) else {
            continue;
        };
        let d = item.get(scope.files()).clone();
        build.push_decl(DeclEntry {
            key: key.clone(),
            name: scope.ir_name(m, d.name),
            vis: d.vis(),
            gated: scope
                .capability(m)
                .map(|k| crate::keyed::CapabilityKey(k.into())),
            kind: DeclSpec::Const {
                ty: types.key_of(ty),
                value,
            },
        });
    }
}

/// Reorder the built rows into the declaration order the export surface
/// and snapshot have always carried: functions, structs with their
/// methods, enums, interfaces with their methods, aliases, consts.
fn order_decls(scope: &PkgScope<'_>, build: &mut Build<'_>) {
    let files = scope.files();
    let mut order: Vec<crate::keyed::NodeKey> = Vec::new();
    for m in files.modules() {
        for &it in files.items(m) {
            if matches!(it, ItemRef::Fn(_)) {
                let k = scope.node_key(m, it.any());
                if build.decl(&k).is_some() {
                    order.push(k);
                }
            }
        }
    }
    for m in files.modules() {
        for &it in files.items(m) {
            if let ItemRef::Struct(_) = it {
                let k = scope.node_key(m, it.any());
                if let Some(e) = build.decl(&k) {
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
                let k = scope.node_key(m, it.any());
                if build.decl(&k).is_some() {
                    order.push(k);
                }
            }
        }
    }
    for m in files.modules() {
        for &it in files.items(m) {
            if let ItemRef::Interface(_) = it {
                let k = scope.node_key(m, it.any());
                if let Some(e) = build.decl(&k) {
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
                let k = scope.node_key(m, it.any());
                if build.decl(&k).is_some() {
                    order.push(k);
                }
            }
        }
    }
    for m in files.modules() {
        for &it in files.items(m) {
            if let ItemRef::ModuleConst(_) = it {
                let k = scope.node_key(m, it.any());
                if build.decl(&k).is_some() {
                    order.push(k);
                }
            }
        }
    }
    let existing: Vec<DeclEntry> = build.decls().to_vec();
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
    build.put_decls(ordered);
}

fn fd_vis(v: Option<Vis>) -> Vis {
    v.unwrap_or(Vis::Self_)
}
