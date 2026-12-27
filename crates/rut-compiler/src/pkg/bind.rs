//! Dependency binding: binds surfaces, declarations, types and bodies
//! from already-compiled dependency data into this package's local
//! tables. The binder never reads another package's source or scope.

use rut_ast::Vis;
use rut_ir::program::Linkage;
use rut_ir::types::TypeId;
use rut_ir::{IdentId, Interner, Name};

use crate::filed::InFile;
use crate::graph::{CompileInputs, ImportLeaf, ImportTarget};
use crate::host::HostRows;
use crate::keyed::{
    BodyKey, DeclEntry, DeclSpec, ExportTarget, GenericParamKey, IfaceKey, ModuleRef, NodeKey,
    TypeKey,
};
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::lower::place::PlaceCtx;
use crate::pkg::scope::GenMethodRow;
use crate::pkg::scope::{DepMod, ForeignFn, ForeignGeneric, ForeignGenericFn, PkgScope, Site};
use crate::pkg::state::{TcResult, Types};
use crate::pkg::templates::intern_open_key;
use crate::session::files::ModuleFileSpan;

/// One bound export edge of the current package (re-export/namespace).
#[derive(Clone, Debug)]
pub(crate) struct BoundExport {
    pub(crate) module: ModuleId,
    pub(crate) name: Name,
    pub(crate) vis: Vis,
    pub(crate) target: ExportTarget,
    pub(crate) gated: Option<crate::keyed::CapabilityKey>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Bound {
    pub(crate) exports: Vec<BoundExport>,
    pub(crate) sites: std::collections::HashSet<(ModuleId, IdentId)>,
}

struct FnTarget<'a> {
    entry: &'a DeclEntry,
    name: &'a Name,
}

struct TypeTarget<'a> {
    entry: &'a DeclEntry,
    ty: TypeId,
}

struct StructTarget<'a> {
    data: &'a crate::keyed::PkgCompiledData,
    entry: &'a DeclEntry,
    site: Site,
    target_name: IdentId,
    row_name: &'a Name,
}

struct NamedTarget<'a> {
    leaf: &'a ImportLeaf,
    file: ModuleId,
    target_name: IdentId,
    leaf_text: &'a str,
    entry: &'a DeclEntry,
    row: Option<&'a crate::keyed::ExportRow>,
    bound: &'a mut Bound,
}

struct DepModTarget<'a> {
    data: &'a crate::keyed::PkgCompiledData,
    module: ModuleId,
    depth: u32,
}

struct DepModBind<'a> {
    data: &'a crate::keyed::PkgCompiledData,
    module: ModuleId,
    target_name: IdentId,
    leaf_text: &'a str,
    leaf: &'a ImportLeaf,
    file: ModuleId,
    bound: &'a mut Bound,
    gated: Option<crate::keyed::CapabilityKey>,
}

fn cap_static(key: &crate::keyed::CapabilityKey) -> &'static str {
    crate::manifest::Builtin::ALL_KEYS
        .iter()
        .copied()
        .find(|k| *k == &*key.0)
        .expect("a capability key is one of the manifest's keys")
}

fn path_segments(data: &crate::keyed::PkgCompiledData, module: ModuleId) -> Vec<Box<str>> {
    let name = crate::mods::ModuleEdges::name_of(data.module_path(module));
    name.split('/')
        .filter(|s| !s.is_empty())
        .map(Box::from)
        .collect()
}

fn ctx_mut<'a, 'g>(
    inputs: &'g CompileInputs,
    scope: &'g PkgScope<'a>,
    types: &'g mut Types,
    names: &'g mut Interner,
    hosts: &'g mut HostRows,
    build: &'g mut Build<'a>,
) -> PlaceCtx<'a, 'g> {
    PlaceCtx {
        inputs,
        scope,
        types,
        names,
        pkg: scope.own_spec().clone(),
        owner: scope.own_spec().clone(),
        owner_module: ModuleId(0),
        body: None,
        hosts,
        build,
    }
}

fn place<'a>(
    inputs: &CompileInputs,
    scope: &PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    key: &TypeKey,
) -> TcResult<TypeId> {
    let open = key.mentions_generic_param();
    let mut ctx = ctx_mut(inputs, scope, types, names, hosts, build);
    let result = if open {
        intern_open_key(&mut ctx, key)
    } else {
        Types::place(&mut ctx, key, ModuleFileSpan::NONE)
    };
    match result {
        Ok(t) => Ok(t),
        Err(e) => {
            let _ = e.record(&mut ctx, ModuleFileSpan::NONE);
            Err(())
        }
    }
}

fn place_iface<'a>(
    inputs: &CompileInputs,
    scope: &PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    key: &IfaceKey,
) -> TcResult<u32> {
    let mut ctx = ctx_mut(inputs, scope, types, names, hosts, build);
    match Types::place_iface(&mut ctx, key, ModuleFileSpan::NONE) {
        Ok(id) => Ok(id),
        Err(e) => {
            let _ = e.record(&mut ctx, ModuleFileSpan::NONE);
            Err(())
        }
    }
}

fn generic_key(entry: &DeclEntry, generics: &[Name]) -> TypeKey {
    TypeKey::Decl {
        decl: entry.key.clone(),
        type_args: generics
            .iter()
            .map(|g| {
                TypeKey::GenericParam(GenericParamKey {
                    owner: entry.key.clone(),
                    param: g.clone(),
                })
            })
            .collect(),
    }
}

fn iface_key_for(entry: &DeclEntry, generics: &[Name]) -> IfaceKey {
    IfaceKey::Decl {
        decl: entry.key.clone(),
        type_args: if generics.is_empty() {
            Vec::new()
        } else {
            generics
                .iter()
                .map(|g| {
                    TypeKey::GenericParam(GenericParamKey {
                        owner: entry.key.clone(),
                        param: g.clone(),
                    })
                })
                .collect()
        },
    }
}

fn body_key(decl: &NodeKey) -> BodyKey {
    BodyKey::Node {
        node: decl.clone(),
        type_args: Vec::new(),
    }
}

fn make_fn<'a>(
    inputs: &CompileInputs,
    scope: &PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: FnTarget<'_>,
) -> TcResult<ForeignFn> {
    let FnTarget { entry, name } = target;
    let DeclSpec::Function {
        generics,
        params,
        ret,
        linkage,
        ..
    } = &entry.kind
    else {
        return Err(());
    };
    let mut ptys = Vec::new();
    for p in params {
        ptys.push(place(inputs, scope, types, names, hosts, build, p)?);
    }
    let rty = place(inputs, scope, types, names, hosts, build, ret)?;
    let key = body_key(&entry.key);
    // Intrinsic free rows lower inline from the compiler table and have
    // no compiled body slot; every other linked function reserves its
    // keyed slot here.
    let slot = if *linkage == Linkage::Intrinsic {
        0
    } else {
        build.body_slot(key.clone()).0
    };
    let host = if *linkage == Linkage::Host {
        inputs
            .data(&entry.key.pkg)
            .and_then(|d| d.registration(&key))
            .map(|s| s.to_string())
    } else {
        None
    };
    Ok(ForeignFn {
        name: name.clone(),
        func: slot,
        params: ptys,
        ret: rty,
        host,
        type_params: generics.len() as u32,
        is_intrinsic: *linkage == Linkage::Intrinsic,
        decl: Some(entry.key.clone()),
    })
}

fn make_generic_fn<'a>(
    inputs: &CompileInputs,
    scope: &PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: FnTarget<'_>,
) -> TcResult<ForeignGenericFn> {
    let FnTarget { entry, name } = target;
    let DeclSpec::Function {
        generics,
        params,
        ret,
        linkage,
        ..
    } = &entry.kind
    else {
        return Err(());
    };
    let mut args = Vec::new();
    for p in params {
        args.push(place(inputs, scope, types, names, hosts, build, p)?);
    }
    let ret_id = place(inputs, scope, types, names, hosts, build, ret)?;
    let data = inputs.data(&entry.key.pkg).ok_or(())?;
    Ok(ForeignGenericFn {
        name: name.clone(),
        owner: entry.key.pkg.clone(),
        decl_module: path_segments(data, entry.key.module),
        params: generics.clone(),
        args,
        ret: ret_id,
        is_intrinsic: *linkage == Linkage::Intrinsic,
        decl: Some(entry.key.clone()),
    })
}

fn bind_struct_members<'a>(
    inputs: &CompileInputs,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: TypeTarget<'_>,
) -> TcResult<()> {
    let TypeTarget { entry, ty } = target;
    let DeclSpec::Struct {
        methods, linkage, ..
    } = &entry.kind
    else {
        return Ok(());
    };
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    for mkey in methods {
        let Some(m) = inputs.data(&mkey.pkg).and_then(|d| d.decl(mkey)).cloned() else {
            continue;
        };
        let DeclSpec::Method {
            params,
            ret,
            generics: mgen,
            marker,
            ..
        } = &m.kind
        else {
            continue;
        };
        let mut ptys = Vec::new();
        let mut ok = true;
        for p in params {
            match place(inputs, scope, types, names, hosts, build, p) {
                Ok(t) => ptys.push(t),
                Err(()) => ok = false,
            }
        }
        let rty = match place(inputs, scope, types, names, hosts, build, ret) {
            Ok(t) => t,
            Err(()) => continue,
        };
        if !ok {
            continue;
        }
        // Foreign method bodies resolve through their declaration's key
        // at the call site; binding must not reserve an eager body slot.
        let fid = 0;
        rows.push(GenMethodRow {
            name: m.name.clone(),
            params: ptys,
            ret: rty,
            fid,
            generics: mgen.clone(),
            marker: if marker.as_ref().map(|n| n.id) == Some(rut_ir::sym::DISPOSAL_MARKER) {
                1
            } else {
                0
            },
        });
        keys.push(Some(mkey.clone()));
    }
    if !rows.is_empty() {
        let methods = rows;
        if !scope
            .foreign_inherents()
            .iter()
            .any(|r| r.target == ty && r.owner.as_ref() == Some(&entry.key))
        {
            scope.record_members(
                ty,
                methods,
                *linkage == Linkage::Intrinsic,
                Some(entry.key.clone()),
                keys,
            );
        }
    }
    Ok(())
}

fn bind_impls<'a>(
    inputs: &CompileInputs,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: TypeTarget<'_>,
) -> TcResult<()> {
    let TypeTarget { entry, ty } = target;
    let DeclSpec::Struct {
        crossable_impls, ..
    } = &entry.kind
    else {
        return Ok(());
    };
    let mut ids = Vec::new();
    for ik in crossable_impls {
        if let Ok(id) = place_iface(inputs, scope, types, names, hosts, build, ik) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    scope.record_foreign_impls(ty, ids);
    Ok(())
}

fn bind_struct<'a>(
    inputs: &CompileInputs,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: StructTarget<'_>,
) -> TcResult<()> {
    let StructTarget {
        data,
        entry,
        site,
        target_name,
        row_name,
    } = target;
    let DeclSpec::Struct {
        generics, linkage, ..
    } = &entry.kind
    else {
        return Ok(());
    };
    let intrinsic = *linkage == Linkage::Intrinsic;
    if generics.is_empty() {
        let key = TypeKey::Decl {
            decl: entry.key.clone(),
            type_args: Vec::new(),
        };
        let ty = place(inputs, scope, types, names, hosts, build, &key)?;
        if intrinsic {
            types.record_intrinsic(ty);
        }
        scope.record_foreign_type(site, target_name, ty);
        bind_impls(
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            TypeTarget { entry, ty },
        )?;
        bind_struct_members(
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            TypeTarget { entry, ty },
        )?;
        // enums reach the member-path registry from their own arm; a
        // struct's impl rows are placed by place_decl itself.
        let _ = data;
    } else {
        let key = generic_key(entry, generics);
        let tpl = place(inputs, scope, types, names, hosts, build, &key)?;
        if intrinsic {
            types.record_intrinsic(tpl);
        }
        scope.record_foreign_type(site, target_name, tpl);
        scope.record_foreign_generic(
            target_name,
            entry.key.pkg.clone(),
            generics.clone(),
            tpl,
            entry.key.clone(),
        );
        scope.record_foreign_template(target_name, tpl);
        scope.record_foreign_generic_impl_params(target_name, generics.clone());
        scope.record_decl_owner(target_name, entry.key.pkg.clone());
        bind_impls(
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            TypeTarget { entry, ty: tpl },
        )?;
        bind_struct_members(
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            TypeTarget { entry, ty: tpl },
        )?;
    }
    let _ = row_name;
    Ok(())
}

fn bind_named_decl<'a>(
    inputs: &CompileInputs,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: NamedTarget<'_>,
) -> TcResult<()> {
    let NamedTarget {
        leaf,
        file,
        target_name,
        leaf_text,
        entry,
        row,
        bound,
    } = target;
    let site = Site::Module(file);
    let name = Name::new(target_name, leaf_text);
    scope.record_foreign_origin(target_name, entry.key.pkg.clone());
    scope.record_decl_owner(target_name, entry.key.pkg.clone());
    match &entry.kind {
        DeclSpec::Function { .. } => {
            let generics_empty =
                matches!(&entry.kind, DeclSpec::Function { generics, .. } if generics.is_empty());
            if !generics_empty {
                let gf = make_generic_fn(
                    inputs,
                    scope,
                    types,
                    names,
                    hosts,
                    build,
                    FnTarget { entry, name: &name },
                )?;
                scope.record_foreign_generic_fn(
                    site,
                    gf.name,
                    gf.owner,
                    gf.decl_module,
                    gf.params,
                    gf.args,
                    gf.ret,
                    gf.is_intrinsic,
                    gf.decl,
                );
            } else {
                let f = make_fn(
                    inputs,
                    scope,
                    types,
                    names,
                    hosts,
                    build,
                    FnTarget { entry, name: &name },
                )?;
                scope.record_foreign_fn(
                    site,
                    name,
                    f.func,
                    f.params,
                    f.ret,
                    f.host,
                    f.type_params,
                    f.is_intrinsic,
                    f.decl,
                );
            }
        }
        DeclSpec::Interface { generics, .. } => {
            let key = iface_key_for(entry, generics);
            let id = place_iface(inputs, scope, types, names, hosts, build, &key)?;
            scope.record_foreign_iface_decl(Some(target_name), id, generics.len(), key);
        }
        DeclSpec::Struct { generics, .. } => {
            bind_struct(
                inputs,
                scope,
                types,
                names,
                hosts,
                build,
                StructTarget {
                    data: inputs.data(&entry.key.pkg).unwrap(),
                    entry,
                    site,
                    target_name,
                    row_name: &name,
                },
            )?;
            let _ = generics;
        }
        DeclSpec::Enum { members, .. } => {
            let key = TypeKey::Decl {
                decl: entry.key.clone(),
                type_args: Vec::new(),
            };
            let ty = place(inputs, scope, types, names, hosts, build, &key)?;
            scope.record_foreign_type(site, target_name, ty);
            scope.record_foreign_enum(site, target_name, ty, members.clone());
        }
        DeclSpec::Alias { target } => {
            let target_key = match target {
                crate::keyed::AliasTarget::Type(t) => t.clone(),
                crate::keyed::AliasTarget::Union(_) => TypeKey::Fixed(rut_ir::types::TY_ERR),
            };
            let ty = place(inputs, scope, types, names, hosts, build, &target_key)?;
            scope.record_foreign_type(site, target_name, ty);
        }
        _ => {}
    }
    bound.sites.insert((file, target_name));
    if leaf.is_reexport(scope.files()) {
        let vis = leaf.node.get(scope.files()).vis();
        if vis != Vis::Self_ {
            bound.exports.push(BoundExport {
                module: file,
                name: Name::new(target_name, leaf_text),
                vis,
                target: ExportTarget::Decl(entry.key.clone()),
                gated: row
                    .and_then(|r| r.gated.clone())
                    .or_else(|| entry.gated.clone()),
            });
        }
    }
    Ok(())
}

fn build_dep_mod<'a>(
    inputs: &CompileInputs,
    scope: &PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: DepModTarget<'_>,
) -> TcResult<DepMod> {
    let DepModTarget {
        data,
        module,
        depth,
    } = target;
    let mut tree = DepMod {
        module_path: Some(data.module_path(module).into()),
        ..DepMod::default()
    };
    if depth > 32 {
        return Ok(tree);
    }
    let module_ref = crate::keyed::ModuleRef {
        pkg: data.spec.clone(),
        module,
    };
    let rows = inputs.surface(&module_ref).unwrap_or(&[]).to_vec();
    let mut surface_gate: Option<crate::keyed::CapabilityKey> = None;
    for row in rows {
        if row.vis != Vis::Pub {
            continue;
        }
        if let Some(g) = &row.gated {
            if !scope.pkg_declares(&g.0) {
                if matches!(&row.target, ExportTarget::Namespace(_)) {
                    tree.children.insert(
                        row.name.id,
                        DepMod {
                            gated: Some(cap_static(g)),
                            ..DepMod::default()
                        },
                    );
                } else {
                    surface_gate = Some(g.clone());
                }
                continue;
            }
        }
        if let ExportTarget::Decl(key) = &row.target {
            tree.decls.insert(row.name.id, key.clone());
        }
        match &row.target {
            ExportTarget::Namespace(m) => {
                if let Some(child_data) = inputs.data(&m.pkg) {
                    let child = build_dep_mod(
                        inputs,
                        scope,
                        types,
                        names,
                        hosts,
                        build,
                        DepModTarget {
                            data: child_data,
                            module: m.module,
                            depth: depth + 1,
                        },
                    )?;
                    tree.children.insert(row.name.id, child);
                }
            }
            ExportTarget::Decl(key) => {
                let Some(entry) = inputs.data(&key.pkg).and_then(|d| d.decl(key)).cloned() else {
                    continue;
                };
                match &entry.kind {
                    DeclSpec::Function { generics, .. } => {
                        if generics.is_empty() {
                            tree.fns.insert(
                                row.name.id,
                                make_fn(
                                    inputs,
                                    scope,
                                    types,
                                    names,
                                    hosts,
                                    build,
                                    FnTarget {
                                        entry: &entry,
                                        name: &row.name,
                                    },
                                )?,
                            );
                        } else {
                            tree.generic_fns.insert(
                                row.name.id,
                                make_generic_fn(
                                    inputs,
                                    scope,
                                    types,
                                    names,
                                    hosts,
                                    build,
                                    FnTarget {
                                        entry: &entry,
                                        name: &row.name,
                                    },
                                )?,
                            );
                        }
                    }
                    DeclSpec::Struct { generics, .. } => {
                        if generics.is_empty() {
                            let key = TypeKey::Decl {
                                decl: entry.key.clone(),
                                type_args: Vec::new(),
                            };
                            let ty = place(inputs, scope, types, names, hosts, build, &key)?;
                            tree.types.insert(row.name.id, ty);
                        } else {
                            let key = generic_key(&entry, generics);
                            let t = place(inputs, scope, types, names, hosts, build, &key)?;
                            tree.generic_types.insert(
                                row.name.id,
                                ForeignGeneric {
                                    owner: entry.key.pkg.clone(),
                                    params: generics.clone(),
                                    template: t,
                                    decl: entry.key.clone(),
                                },
                            );
                        }
                    }
                    DeclSpec::Enum { .. } | DeclSpec::Alias { .. } => {
                        let key = TypeKey::Decl {
                            decl: entry.key.clone(),
                            type_args: Vec::new(),
                        };
                        let ty = place(inputs, scope, types, names, hosts, build, &key)?;
                        tree.types.insert(row.name.id, ty);
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(g) = surface_gate {
        return Ok(DepMod {
            gated: Some(cap_static(&g)),
            ..DepMod::default()
        });
    }
    Ok(tree)
}

fn bind_dep_mod<'a>(
    inputs: &CompileInputs,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
    target: DepModBind<'_>,
) -> TcResult<()> {
    let DepModBind {
        data,
        module,
        target_name,
        leaf_text,
        leaf,
        file,
        bound,
        gated,
    } = target;
    let tree = build_dep_mod(
        inputs,
        scope,
        types,
        names,
        hosts,
        build,
        DepModTarget {
            data,
            module,
            depth: 0,
        },
    )?;
    if let Some(key) = tree.gated {
        build.err(leaf.span, crate::pkg::scope::gate_msg(key));
        return Err(());
    }
    scope.record_foreign_mod(Site::Module(file), target_name, tree);
    bound.sites.insert((file, target_name));
    scope.record_foreign_origin(target_name, data.spec.clone());
    if leaf.is_reexport(scope.files()) {
        let vis = leaf.node.get(scope.files()).vis();
        if vis != Vis::Self_ {
            bound.exports.push(BoundExport {
                module: file,
                name: Name::new(target_name, leaf_text),
                vis,
                target: ExportTarget::Namespace(ModuleRef {
                    pkg: data.spec.clone(),
                    module,
                }),
                gated,
            });
        }
    }
    Ok(())
}

/// Bind every imported dependency surface/declaration/type/body into
/// this package's local tables, and record the bound-leaf ledger.
pub(crate) fn deps<'a>(
    inputs: &CompileInputs,
    names: &mut Interner,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    build: &mut Build<'a>,
    hosts: &mut HostRows,
) -> TcResult<Bound> {
    let mut bound = Bound::default();
    let mut refused = false;
    for (prim, n, i) in rut_ir::primitives::prim_methods() {
        scope.add_builtin_impl(n, prim, i);
    }
    let leaves: Vec<ImportLeaf> = inputs.imports.source_leaves().cloned().collect();
    for leaf in &leaves {
        let ImportTarget::Dep {
            pkg,
            graph_node,
            module,
            decl,
            namespace,
            alias,
        } = &leaf.target
        else {
            // own-package re-export rows become surfaces
            if leaf.is_reexport(scope.files()) {
                match &leaf.target {
                    ImportTarget::Own {
                        target,
                        decl: d,
                        alias,
                    } => {
                        let name = leaf.name(scope.files());
                        let vis = leaf.node.get(scope.files()).vis();
                        if let Some(node_id) = d {
                            let key = NodeKey {
                                pkg: scope.own_spec().clone(),
                                module: *target,
                                node: *node_id,
                            };
                            bound.exports.push(BoundExport {
                                module: leaf.file,
                                name: Name::new(
                                    *alias,
                                    scope
                                        .files()
                                        .text(InFile::new(leaf.file, name.span))
                                        .to_string(),
                                ),
                                vis,
                                target: ExportTarget::Decl(key),
                                gated: scope
                                    .capability(*target)
                                    .map(|k| crate::keyed::CapabilityKey(k.into())),
                            });
                        }
                    }
                    ImportTarget::OwnNamespace { target, alias } => {
                        let name = leaf.name(scope.files());
                        let vis = leaf.node.get(scope.files()).vis();
                        bound.exports.push(BoundExport {
                            module: leaf.file,
                            name: Name::new(
                                *alias,
                                scope
                                    .files()
                                    .text(InFile::new(leaf.file, name.span))
                                    .to_string(),
                            ),
                            vis,
                            target: ExportTarget::Namespace(ModuleRef {
                                pkg: scope.own_spec().clone(),
                                module: *target,
                            }),
                            gated: scope
                                .capability(*target)
                                .map(|k| crate::keyed::CapabilityKey(k.into())),
                        });
                    }
                    ImportTarget::Dep { .. } => {}
                }
            }
            continue;
        };
        let Some(data) = inputs
            .deps
            .iter()
            .chain(inputs.closure.iter())
            .find(|d| d.graph_node == *graph_node)
            .map(|d| &d.data)
        else {
            continue;
        };
        let file = leaf.file;
        let leaf_name = leaf.name(scope.files());
        let leaf_text = scope
            .files()
            .text(crate::filed::InFile::new(file, leaf_name.span))
            .to_string();
        let target_name = *alias;
        if *namespace {
            if let Some(g) = &leaf.gated {
                if !scope.pkg_declares(&g.0) {
                    build.err(leaf.span, crate::pkg::scope::gate_msg(&g.0));
                    refused = true;
                    continue;
                }
            }
            bind_dep_mod(
                inputs,
                scope,
                types,
                names,
                hosts,
                build,
                DepModBind {
                    data,
                    module: *module,
                    target_name,
                    leaf_text: &leaf_text,
                    leaf,
                    file,
                    bound: &mut bound,
                    gated: leaf.gated.clone(),
                },
            )?;
            continue;
        }
        let Some(node_id) = decl else {
            continue;
        };
        let key = NodeKey {
            pkg: pkg.clone(),
            module: *module,
            node: *node_id,
        };
        let Some(entry) = data.decl(&key).cloned() else {
            continue;
        };
        let module_ref = crate::keyed::ModuleRef {
            pkg: pkg.clone(),
            module: *module,
        };
        let row = inputs
            .resolve_export(&module_ref, entry.name.id)
            .filter(|e| e.target == ExportTarget::Decl(key.clone()))
            .cloned()
            .or_else(|| {
                inputs
                    .surface(&module_ref)?
                    .iter()
                    .find(|e| e.target == ExportTarget::Decl(key.clone()))
                    .cloned()
            });
        if let Some(r) = &row {
            if r.vis != Vis::Pub {
                continue;
            }
            if let Some(gated) = &r.gated {
                if !scope.pkg_declares(&gated.0) {
                    build.err(leaf.span, crate::pkg::scope::gate_msg(&gated.0));
                    refused = true;
                    continue;
                }
            }
        }
        // Generic templates can be referenced transitively without a
        // direct name binding; register every exported generic struct
        // below in a second pass.
        bind_named_decl(
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            NamedTarget {
                leaf,
                file,
                target_name,
                leaf_text: &leaf_text,
                entry: &entry,
                row: row.as_ref(),
                bound: &mut bound,
            },
        )?;
    }
    // Generic struct templates cross implicitly through signatures.
    for d in inputs.deps.iter().chain(inputs.closure.iter()) {
        let data = &d.data;
        let mut generic_keys: Vec<NodeKey> = Vec::new();
        for s in &data.surfaces {
            for e in &s.exports {
                if let ExportTarget::Decl(k) = &e.target {
                    if let Some(entry) = data.decl(k) {
                        if matches!(&entry.kind, DeclSpec::Struct { generics, .. } if !generics.is_empty())
                            && !generic_keys.contains(k)
                        {
                            generic_keys.push(k.clone());
                        }
                    }
                }
            }
        }
        for k in generic_keys {
            let Some(entry) = data.decl(&k).cloned() else {
                continue;
            };
            let DeclSpec::Struct { generics, .. } = &entry.kind else {
                continue;
            };
            // The prelude's intrinsic generic templates (e.g. `Weak`,
            // `Future`) bind only through an explicit `import` (the
            // import-gated ambient law); the closure scan below brings
            // ordinary source generics across implicitly. Registering
            // a prelude intrinsic generic here would shadow a user
            // struct with the same spelling.
            if d.kind == crate::session::DepKind::Prelude
                && matches!(
                    &entry.kind,
                    DeclSpec::Struct {
                        linkage: Linkage::Intrinsic,
                        ..
                    }
                )
            {
                continue;
            }
            let key = generic_key(&entry, generics);
            let Ok(tpl) = place(inputs, scope, types, names, hosts, build, &key) else {
                continue;
            };
            if match &entry.kind {
                DeclSpec::Struct { linkage, .. } => *linkage == Linkage::Intrinsic,
                _ => false,
            } {
                types.record_intrinsic(tpl);
            }
            let ident = entry.name.id;
            if !scope.foreign_generics_of().contains_key(&ident) {
                scope.record_foreign_generic(
                    ident,
                    entry.key.pkg.clone(),
                    generics.clone(),
                    tpl,
                    entry.key.clone(),
                );
                scope.record_foreign_template(ident, tpl);
                scope.record_foreign_generic_impl_params(ident, generics.clone());
                scope.record_decl_owner(ident, entry.key.pkg.clone());
                let _ = bind_impls(
                    inputs,
                    scope,
                    types,
                    names,
                    hosts,
                    build,
                    TypeTarget {
                        entry: &entry,
                        ty: tpl,
                    },
                );
                let _ = bind_struct_members(
                    inputs,
                    scope,
                    types,
                    names,
                    hosts,
                    build,
                    TypeTarget {
                        entry: &entry,
                        ty: tpl,
                    },
                );
            }
        }
        // prelude names for the hint set
        if d.kind == crate::session::DepKind::Prelude {
            for row in data.surface(ModuleId(0)) {
                if row.vis == Vis::Pub {
                    scope.record_pub_prelude(row.name.id);
                }
            }
        }
    }
    if refused {
        return Err(());
    }
    bind_placed_structs(inputs, scope, types, names, hosts, build);
    Ok(bound)
}

fn bind_placed_structs<'a>(
    inputs: &CompileInputs,
    scope: &mut PkgScope<'a>,
    types: &mut Types,
    names: &mut Interner,
    hosts: &mut HostRows,
    build: &mut Build<'a>,
) {
    // Every foreign struct a bound signature or field placed gets its
    // inherent surface (and crossed conformance) laid here, not only
    // the structs the package spelled by name. A method's return type
    // may place a new foreign struct, so repeat until no fresh row
    // appears (the surface is one transitive closure).
    let mut done: Vec<TypeId> = Vec::new();
    loop {
        let mut foreign_structs: Vec<(TypeId, NodeKey)> = types
            .key_rows()
            .filter_map(|(ty, key)| match key {
                TypeKey::Decl { decl, .. }
                    if decl.pkg != *scope.own_spec() && !done.contains(&ty) =>
                {
                    Some((ty, decl.clone()))
                }
                _ => None,
            })
            .collect();
        foreign_structs.sort_by_key(|(ty, decl)| {
            (
                ty.as_bits(),
                decl.pkg.to_string(),
                decl.module.0,
                decl.node.idx,
            )
        });
        foreign_structs.dedup_by(|a, b| a.0 == b.0);
        if foreign_structs.is_empty() {
            break;
        }
        for (ty, decl) in foreign_structs {
            if done.contains(&ty) {
                continue;
            }
            done.push(ty);
            let Some(data) = inputs.data(&decl.pkg) else {
                continue;
            };
            let Some(entry) = data.decl(&decl).cloned() else {
                continue;
            };
            if !matches!(&entry.kind, DeclSpec::Struct { .. }) {
                continue;
            }
            scope.record_foreign_origin(entry.name.id, entry.key.pkg.clone());
            scope.record_decl_owner(entry.name.id, entry.key.pkg.clone());
            let _ = bind_impls(
                inputs,
                scope,
                types,
                names,
                hosts,
                build,
                TypeTarget { entry: &entry, ty },
            );
            let _ = bind_struct_members(
                inputs,
                scope,
                types,
                names,
                hosts,
                build,
                TypeTarget { entry: &entry, ty },
            );
        }
    }
}

pub(crate) fn must_bind(scope: &PkgScope, bound: &Bound, build: &mut Build) -> TcResult<()> {
    let mut ambient: std::collections::HashSet<IdentId> = rut_ir::primitives::prim_methods()
        .into_iter()
        .map(|(_, n, _)| n)
        .collect();
    for dep in scope.foreign_iface_decls_iter() {
        ambient.insert(dep);
    }
    let mut reported = std::collections::HashSet::new();
    let files = scope.files();
    let mut unbound = false;
    for b in scope.import_index().bindings() {
        let leaf = b.name(files).ident;
        if bound.sites.contains(&(b.file, leaf)) || ambient.contains(&leaf) {
            continue;
        }
        if !reported.insert((b.file, leaf)) {
            continue;
        }
        let leaf_name = b.text(files).to_string();
        let dep = b.node.get(files).spec.text.clone();
        let msg = format!("`{leaf_name}` is not exported by `{dep}` — mark it `export` there");
        build.err(b.span, msg);
        unbound = true;
    }
    if unbound {
        Err(())
    } else {
        Ok(())
    }
}
