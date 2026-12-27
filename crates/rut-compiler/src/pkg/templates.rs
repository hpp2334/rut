//! The template closure and specialization (Phase 5 Part B).
//!
//! A template is a generic body's typed IR, typechecked once in its
//! owner against `#<param>` placeholder rows. A consumer (or its own
//! package) specializes it: substitute the exact `GenericParamKey`
//! leaves, place the concrete keys in the local table, and lower it into
//! a local body slot.

use std::collections::{HashSet, VecDeque};

use rut_ast::{AnyHandle, FieldDeclNode, FnNode, Handle, MethodDeclNode, NodeKindId};
use rut_ir::types::{FieldInfo, FieldVis, TyKind, TypeId};
use rut_ir::{sym, Name};

use crate::filed::InFile;
use crate::keyed::{
    BodyKey, BoundRow, BoundTarget, DeclEntry, DeclSpec, FieldRow, GenericParamKey, IfaceKey,
    LocalBody, NodeKey, PlaceError, Specialization, Template, TypeKey,
};
use crate::pkg::lower::place::PlaceCtx;
use crate::pkg::lower::FuncShape;
use crate::pkg::state::{BodyNode, BodySpec, TcResult, Types};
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

fn generic_param_keys(owner: &NodeKey, generics: &[rut_ir::Name]) -> Vec<GenericParamKey> {
    generics
        .iter()
        .map(|g| GenericParamKey {
            owner: owner.clone(),
            param: g.clone(),
        })
        .collect()
}

fn placeholder_subst(
    ctx: &mut PlaceCtx<'_, '_>,
    key: &NodeKey,
    generics: &[rut_ir::Name],
) -> Vec<(rut_ir::Name, TypeId)> {
    generics
        .iter()
        .map(|g| {
            let id = ctx.types.param_placeholder(pkg_filed(key), g.clone());
            (g.clone(), id)
        })
        .collect()
}

fn find_fn(ctx: &PlaceCtx<'_, '_>, key: &NodeKey) -> Option<InFile<Handle<FnNode>>> {
    ctx.decl(key)?;
    let any = AnyHandle {
        kind: key.node.kind,
        idx: key.node.idx,
    };
    any.downcast::<FnNode>().map(|h| InFile::new(key.module, h))
}

fn find_method(ctx: &PlaceCtx<'_, '_>, key: &NodeKey) -> Option<InFile<Handle<MethodDeclNode>>> {
    ctx.decl(key)?;
    let any = AnyHandle {
        kind: key.node.kind,
        idx: key.node.idx,
    };
    any.downcast::<MethodDeclNode>()
        .map(|h| InFile::new(key.module, h))
}

fn entry_generics(entry: &DeclEntry) -> Vec<rut_ir::Name> {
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

fn typecheck_function(ctx: &mut PlaceCtx<'_, '_>, entry: &DeclEntry) -> TcResult<Option<Template>> {
    let Some(node) = find_fn(ctx, &entry.key) else {
        return Ok(None);
    };
    let fd = node.get(ctx.scope.files());
    if fd.body.is_none() {
        return Ok(None);
    }
    let generics = entry_generics(entry);
    if generics.is_empty() {
        return Ok(None);
    }
    let subst = placeholder_subst(ctx, &entry.key, &generics);
    let inst = BodySpec {
        key: BodyNode::Free(ctx.scope.in_pkg(node)),
        subst,
    };
    let ir = {
        let PlaceCtx {
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            ..
        } = ctx;
        crate::pkg::body::FnCompiler::compile(scope, names, inputs, hosts, types, build, &inst, 0)?
    };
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

fn typecheck_method(
    ctx: &mut PlaceCtx<'_, '_>,
    entry: &DeclEntry,
    struct_entry: &DeclEntry,
) -> TcResult<Option<Template>> {
    let Some(node) = find_method(ctx, &entry.key) else {
        return Ok(None);
    };
    let md = node.get(ctx.scope.files());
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
        let id = ctx
            .types
            .param_placeholder(pkg_filed(&struct_entry.key), g.clone());
        subst.push((g.clone(), id));
    }
    for g in &method_generics {
        let id = ctx
            .types
            .param_placeholder(pkg_filed(&entry.key), g.clone());
        subst.push((g.clone(), id));
    }
    let inst = BodySpec {
        key: BodyNode::Method(ctx.scope.in_pkg(node)),
        subst,
    };
    let ir = {
        let PlaceCtx {
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            ..
        } = ctx;
        crate::pkg::body::FnCompiler::compile(scope, names, inputs, hosts, types, build, &inst, 0)?
    };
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

fn typecheck_field_init(
    ctx: &mut PlaceCtx<'_, '_>,
    struct_entry: &DeclEntry,
    field: &FieldRow,
) -> TcResult<Option<Template>> {
    if field.init.is_none() {
        return Ok(None);
    }
    let DeclSpec::Struct { generics, .. } = &struct_entry.kind else {
        return Ok(None);
    };
    let subst = placeholder_subst(ctx, &struct_entry.key, generics);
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
    let sty = {
        let mut p = PlaceCtx {
            inputs: ctx.inputs,
            scope: ctx.scope,
            types: ctx.types,
            names: ctx.names,
            pkg: ctx.pkg.clone(),
            owner: struct_entry.key.pkg.clone(),
            owner_module: struct_entry.key.module,
            body: None,
            hosts: ctx.hosts,
            build: ctx.build,
        };
        intern_open_key(&mut p, &key).map_err(|e| {
            let _ = e.record(&mut p, ModuleFileSpan::NONE);
        })?
    };
    let owner_any = InFile::new(struct_entry.key.module, any_handle(&struct_entry.key));
    let field_any = InFile::new(field.key.module, any_handle(&field.key));
    let init_node: InFile<Handle<FieldDeclNode>> = InFile::new(
        field.key.module,
        AnyHandle {
            kind: field.key.node.kind,
            idx: field.key.node.idx,
        }
        .downcast::<FieldDeclNode>()
        .ok_or(())?,
    );
    let _ = field_any;
    let ir = {
        let PlaceCtx {
            inputs,
            scope,
            types,
            names,
            hosts,
            build,
            ..
        } = ctx;
        crate::pkg::body::field_init_ir(
            scope, names, inputs, hosts, types, build, &subst, sty, owner_any, init_node,
        )?
    };
    let name = rut_ir::Name::new(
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
            keys.extend(call.facts.host_params.iter().cloned());
            if let Some(t) = &call.facts.host_ret {
                keys.push(t.clone());
            }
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

fn place_key(ctx: &mut PlaceCtx<'_, '_>, key: &TypeKey, at: ModuleFileSpan) -> TcResult<()> {
    if key.mentions_generic_param() {
        return Ok(());
    }
    match key {
        TypeKey::Fixed(_) | TypeKey::CaptureCell { .. } => Ok(()),
        _ => {
            if ctx.types.lookup_key(key).is_some() {
                return Ok(());
            }
            match Types::place(ctx, key, at) {
                Ok(_) => Ok(()),
                Err(PlaceError::NotPlaced) => Ok(()),
                Err(e) => e.record(ctx, at),
            }
        }
    }
}

fn place_keys(ctx: &mut PlaceCtx<'_, '_>, keys: &[TypeKey], at: ModuleFileSpan) -> TcResult<()> {
    for k in keys {
        place_key(ctx, k, at)?;
    }
    Ok(())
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
        DeclSpec::Const { ty, value } => {
            keys.push(ty.clone());
            if let crate::keyed::ConstValue::Type(k) = value {
                keys.push(k.clone());
            }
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

/// The fifth (declared-fill) edge: every `TypeKey::Decl` occurrence in
/// the scanned keys brings each implementing method of its owner's own
/// `impls` list (even `public(pkg)`) into the queue when the owner or
/// method is generic.
fn queue_declared_fills(ctx: &PlaceCtx<'_, '_>, keys: &[TypeKey], queue: &mut VecDeque<NodeKey>) {
    let mut decl_keys = Vec::new();
    for k in keys {
        collect_nested_decl_keys(k, &mut decl_keys);
    }
    let decls: Vec<DeclEntry> = ctx.build.decls().to_vec();
    for dk in decl_keys {
        let entry = decls
            .iter()
            .find(|d| d.key == dk)
            .cloned()
            .or_else(|| ctx.decl(&dk).cloned());
        let Some(entry) = entry else { continue };
        // A foreign owner ships its own templates; the declared-fill
        // edge closes only this package's own conformance methods.
        if entry.key.pkg != ctx.pkg {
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
        let mut impl_methods: Vec<rut_ir::IdentId> = Vec::new();
        for ik in impls {
            let entry = match ik {
                IfaceKey::Decl { decl, .. } => ctx.decl(decl).cloned(),
            };
            if let Some(iface) = entry {
                if let DeclSpec::Interface { methods: im, .. } = iface.kind {
                    for mk in im {
                        if let Some(m) = ctx.decl(&mk) {
                            impl_methods.push(m.name.id);
                        }
                    }
                }
            }
        }
        for mkey in methods {
            if let Some(m) = ctx.decl(mkey) {
                let include = impl_methods.contains(&m.name.id);
                let valuable = match &m.kind {
                    DeclSpec::Method { generics: mg, .. } => !generics.is_empty() || !mg.is_empty(),
                    _ => false,
                };
                if include && valuable {
                    queue.push_back(mkey.clone());
                }
            }
        }
    }
}

/// Typecheck the transitive template closure: exported generic
/// functions, public generic methods of every declared struct, every
/// struct's field initializers, and generic call targets reachable from
/// own bodies and the closure.
pub(crate) fn typecheck(ctx: &mut PlaceCtx<'_, '_>) -> TcResult<Vec<Template>> {
    let mut queue: VecDeque<NodeKey> = VecDeque::new();
    let mut visited: HashSet<NodeKey> = HashSet::new();
    let mut templates: Vec<Template> = Vec::new();

    let decls: Vec<DeclEntry> = ctx.build.decls().to_vec();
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
                                vis: rut_ir::types::FieldVis::Pub,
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
        for (_key, ir) in ctx.build.body_ir_entries() {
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
    queue_declared_fills(ctx, &root_keys, &mut queue);

    while let Some(key) = queue.pop_front() {
        if !visited.insert(key.clone()) {
            continue;
        }
        let entry = decls
            .iter()
            .find(|d| d.key == key)
            .cloned()
            .or_else(|| ctx.build.decl(&key).cloned());
        let templ = match key.node.kind {
            NodeKindId::Fn => {
                let Some(entry) = entry else { continue };
                if !is_generic_target(&entry) {
                    continue;
                }
                typecheck_function(ctx, &entry)?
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
                    .or_else(|| ctx.build.decl(&owner).cloned())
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
                typecheck_method(ctx, &entry, &struct_entry)?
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
                typecheck_field_init(ctx, &struct_entry, &field)?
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
        queue_declared_fills(ctx, &keys, &mut queue);
        templates.push(tpl);
    }
    Ok(templates)
}

pub(crate) fn shape_of(ctx: &PlaceCtx<'_, '_>, tpl: &Template, type_args: &[TypeKey]) -> FuncShape {
    let args: Vec<String> = type_args
        .iter()
        .map(|k| ctx.ty_name_key(k).text.to_string())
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
        .map(|p| ctx.types.lookup_key(&p.ty).unwrap_or(rut_ir::types::TY_ERR))
        .collect();
    let ret = ctx
        .types
        .lookup_key(&ir.ret)
        .unwrap_or(rut_ir::types::TY_NIL);
    FuncShape {
        name: name.into(),
        params,
        ret,
        n_captures: 0,
    }
}

/// Specialize a template at concrete `type_args`: substitute its typed
/// IR, place every concrete key, lower it into the keyed body slot.
pub(crate) fn specialize(
    ctx: &mut PlaceCtx<'_, '_>,
    tpl: &Template,
    type_args: &[TypeKey],
    at: ModuleFileSpan,
) -> TcResult<LocalBody> {
    if let Some(body) = ctx.build.find_specialization(&tpl.decl, type_args) {
        return Ok(body);
    }
    let tpl = tpl.clone();
    let type_args = type_args.to_vec();
    let diag = ctx.diag(
        at,
        format!(
            "generic instantiation cycle: `{}` instantiates itself",
            tpl.name.text
        ),
    );
    let _guard = ctx
        .build
        .enter_cycle(tpl.decl.clone(), tpl.decl.pkg.clone(), diag)?;
    let key = BodyKey::Node {
        node: tpl.decl.clone(),
        type_args: type_args.clone(),
    };
    let slot = ctx.build.body_slot(key.clone());
    ctx.build.record_specialization(Specialization {
        generic: tpl.decl.clone(),
        type_args: type_args.clone(),
        body: slot,
    });
    let ir = tpl.ir.substitute(&tpl.params, &type_args);
    let mut keys = Vec::new();
    let mut refs = Vec::new();
    scan_ir(&ir, &mut keys, &mut refs);
    let result = (|| -> TcResult<LocalBody> {
        place_keys(ctx, &keys, at)?;
        let shape = shape_of(ctx, &tpl, &type_args);
        crate::pkg::lower::body(ctx, key, &ir, shape)
    })();
    if result.is_err() {
        ctx.build.undo_specialization(&tpl.decl, &type_args);
    }
    result
}

/// Enumerate closed-union exported generics and specialize each
/// concrete combination: every generic parameter of an exported generic
/// function must carry a `requires` bound whose members are all concrete
/// types (a trait member admits infinitely many satisfiers — that decl
/// stays on the template lane). Each member combination is specialized
/// here so a closed-union body's per-member folds and vtable fills are
/// real bodies before the last `build_vtables` pass.
pub(crate) fn enumerate_closed_unions(ctx: &mut PlaceCtx<'_, '_>) -> TcResult<()> {
    let decls = ctx.build.decls().to_vec();
    let templates = ctx.build.templates().to_vec();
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
                if ctx.types.lookup_key(key).is_none() && !matches!(key, TypeKey::Fixed(_)) {
                    crate::pkg::state::Types::place(ctx, key, ModuleFileSpan::NONE).map_err(
                        |e| {
                            let _ = e.record(ctx, ModuleFileSpan::NONE);
                        },
                    )?;
                }
            }
            let _ = specialize(ctx, &tpl, &combo, ModuleFileSpan::NONE)?;
        }
    }
    Ok(())
}

/// Resolve a body key to a local body id: specialize a template when
/// the key names one (own or foreign), else reserve/reuse its keyed slot.
pub(crate) fn body_fid(
    ctx: &mut PlaceCtx<'_, '_>,
    key: &BodyKey,
    at: ModuleFileSpan,
) -> TcResult<u32> {
    let tpl = match key {
        BodyKey::Node { node, .. } => ctx.template(node).cloned(),
        _ => None,
    };
    if let Some(tpl) = tpl {
        let args = match key {
            BodyKey::Node { type_args, .. } => type_args.clone(),
            _ => Vec::new(),
        };
        return specialize(ctx, &tpl, &args, at).map(|b| b.0);
    }
    Ok(ctx.build.body_slot(key.clone()).0)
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
        if param.id == rut_ir::sym::SELF_TY && owner == self.owner {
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

/// Materialize an open key (with `GenericParam` leaves) into a local
/// type row (template typecheck / template closure).
pub(crate) fn intern_open_key(
    ctx: &mut PlaceCtx<'_, '_>,
    key: &TypeKey,
) -> Result<TypeId, PlaceError> {
    if let Some(id) = ctx.types.lookup_key(key) {
        return Ok(id);
    }
    if let TypeKey::Fixed(id) = key {
        return Ok(*id);
    }
    match key {
        TypeKey::GenericParam(g) => {
            let n = ctx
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
            Ok(ctx.types.param_placeholder(decl, n))
        }
        TypeKey::Decl { decl, type_args } => {
            let reserved = ctx.types.reserve_key(key);
            let entry = ctx.decl(decl).cloned().ok_or(PlaceError::Diagnostic)?;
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
                        let ty = intern_open_key(ctx, &fk)?;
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
                    let requires = requires.clone();
                    for row in &requires {
                        let bounded = subst.bound(row);
                        match bounded.bound {
                            crate::keyed::BoundTarget::Iface(ik) => {
                                Types::place_iface(ctx, &ik, ModuleFileSpan::NONE)?;
                            }
                            crate::keyed::BoundTarget::Type(tk) => {
                                intern_open_key(ctx, &tk)?;
                            }
                            crate::keyed::BoundTarget::Union(tks) => {
                                for tk in tks {
                                    intern_open_key(ctx, &tk)?;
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
                _ => {
                    ctx.types.row_mut(reserved).kind = TyKind::Err;
                }
            }
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Array(e) => {
            let e = intern_open_key(ctx, e)?;
            let reserved = ctx.types.reserve_key(key);
            ctx.types.row_mut(reserved).kind = TyKind::Array { elem: e };
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Opt(e) => {
            let e = intern_open_key(ctx, e)?;
            let reserved = ctx.types.reserve_key(key);
            ctx.types.row_mut(reserved).kind = TyKind::Opt { elem: e };
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Map(k, v) => {
            let k = intern_open_key(ctx, k)?;
            let v = intern_open_key(ctx, v)?;
            let reserved = ctx.types.reserve_key(key);
            ctx.types.row_mut(reserved).kind = TyKind::Map { key: k, val: v };
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Tuple(ts) => {
            let elems: Vec<TypeId> = ts
                .iter()
                .map(|t| intern_open_key(ctx, t))
                .collect::<Result<_, _>>()?;
            let reserved = ctx.types.reserve_key(key);
            ctx.types.row_mut(reserved).kind = TyKind::Struct {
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
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Fn { params, ret } => {
            let ps: Vec<TypeId> = params
                .iter()
                .map(|t| intern_open_key(ctx, t))
                .collect::<Result<_, _>>()?;
            let r = intern_open_key(ctx, ret)?;
            let reserved = ctx.types.reserve_key(key);
            ctx.types.row_mut(reserved).kind = TyKind::Fn { params: ps, ret: r };
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Future(e) => {
            let e = intern_open_key(ctx, e)?;
            let reserved = ctx.types.reserve_key(key);
            ctx.types.row_mut(reserved).kind = TyKind::Future { elem: e };
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Member { .. } | TypeKey::CaptureCell { .. } | TypeKey::Derived { .. } => {
            Types::place(ctx, key, ModuleFileSpan::NONE)
        }
        TypeKey::IfaceObj(iface) => {
            let reserved = ctx.types.reserve_key(key);
            let id = Types::place_iface(ctx, iface, ModuleFileSpan::NONE)?;
            let desc = ctx.types.ifaces().get(id as usize).cloned();
            if let Some(d) = desc {
                ctx.types.row_mut(reserved).kind = TyKind::IfaceObj {
                    iface_id: id,
                    base: d.base,
                    args: d.args,
                };
            }
            let label = ctx.ty_name_key(key);
            ctx.types.row_mut(reserved).name = label;
            Ok(reserved)
        }
        TypeKey::Fixed(id) => Ok(*id),
    }
}
