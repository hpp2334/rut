//! What the graph hands a package compile: the compiled data of the
//! packages it declared and the transitive reference closure beside the
//! import index. Nothing that leaves the graph may borrow the package
//! table (the compile door reads the table again after the stages
//! return).

use rut_ir::Interner;

use crate::identity::Spec;
use crate::keyed::{
    AliasTarget, BodyKey, BoundTarget, CallTarget, ConstValue, ExportTarget, IfaceKey, NodeKey,
    PkgCompiledData, TypeKey,
};
use crate::session::DepKind;
use crate::typed::{Kind, TypedIr};

use super::imports::{ImportIndex, ImportTarget};

/// One reached dependency, borrowed from the graph: its compiled data
/// and how the current unit may reference it. The dep is named by its
/// node index in the collected graph — the binding key import leaves
/// match.
#[derive(Clone)]
pub(crate) struct ReachedDep<'g> {
    pub(crate) graph_node: usize,
    pub(crate) pkg: Spec,
    pub(crate) kind: DepKind,
    pub(crate) data: &'g PkgCompiledData,
}

/// What the graph hands a package compile: the declared deps, the
/// transitive reference closure over already-compiled data (data
/// borrowed), and the unit's resolved imports. The compile's first act
/// re-mints every reached owner into its own table (`Reached::in_names`).
pub(crate) struct Reached<'g> {
    pub(crate) deps: Vec<ReachedDep<'g>>,
    pub(crate) closure: Vec<ReachedDep<'g>>,
    pub(crate) imports: ImportIndex,
}

impl<'g> Reached<'g> {
    /// THE CROSSING (N5): re-mint every row of both lists once into
    /// `names` — the two lists are disjoint — producing the compile's
    /// owned inputs.
    pub(crate) fn in_names(self, names: &mut Interner) -> CompileInputs {
        debug_assert!(self
            .deps
            .iter()
            .all(|d| !self.closure.iter().any(|c| c.graph_node == d.graph_node)));
        let deps = self
            .deps
            .into_iter()
            .map(|d| BoundDep {
                graph_node: d.graph_node,
                pkg: d.pkg,
                kind: d.kind,
                data: d.data.in_names(names),
            })
            .collect();
        let closure = self
            .closure
            .into_iter()
            .map(|d| BoundDep {
                graph_node: d.graph_node,
                pkg: d.pkg,
                kind: d.kind,
                data: d.data.in_names(names),
            })
            .collect();
        CompileInputs {
            deps,
            closure,
            imports: self.imports,
        }
    }
}

/// One bound dependency: its compiled data (owned, re-minted into the
/// compile's table) and how the current unit may reference it.
pub(crate) struct BoundDep {
    pub(crate) graph_node: usize,
    pub(crate) pkg: Spec,
    pub(crate) kind: DepKind,
    pub(crate) data: PkgCompiledData,
}

/// A package compile's inputs: declared deps, the transitive reference
/// closure over already-compiled data, and the unit's resolved imports.
/// Owned, not `Clone` (N5).
pub(crate) struct CompileInputs {
    pub(crate) deps: Vec<BoundDep>,
    pub(crate) closure: Vec<BoundDep>,
    pub(crate) imports: ImportIndex,
}

/// The static facts about one declaration a call op needs.
#[derive(Clone, Debug)]
pub(crate) struct DeclFacts {
    pub(crate) is_async: bool,
    pub(crate) linkage: rut_ir::program::Linkage,
    pub(crate) type_params: usize,
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
    pub(crate) gated: Option<crate::keyed::CapabilityKey>,
    pub(crate) marker: Option<rut_ir::Name>,
}

impl CompileInputs {
    pub(crate) fn data(&self, pkg: &Spec) -> Option<&PkgCompiledData> {
        if let Some(d) = self.declared(pkg.pkg()) {
            if &d.pkg == pkg {
                return Some(&d.data);
            }
        }
        self.deps
            .iter()
            .chain(self.closure.iter())
            .find(|d| &d.pkg == pkg)
            .map(|d| &d.data)
    }

    pub(crate) fn declared(&self, name: &str) -> Option<&BoundDep> {
        self.deps.iter().find(|d| d.pkg.pkg() == name)
    }

    pub(crate) fn dep_exports_named(&self, name: rut_ir::IdentId) -> Vec<&PkgCompiledData> {
        self.deps
            .iter()
            .chain(self.closure.iter())
            .map(|d| &d.data)
            .filter(|data| {
                data.surfaces
                    .iter()
                    .any(|s| s.exports.iter().any(|e| e.name.id == name))
            })
            .collect()
    }

    pub(crate) fn owner_of(&self, key: &TypeKey) -> Option<&PkgCompiledData> {
        let TypeKey::Decl { decl, .. } = key else {
            return None;
        };
        self.data(&decl.pkg)
    }

    pub(crate) fn iface_owner_of(&self, key: &IfaceKey) -> Option<&PkgCompiledData> {
        let IfaceKey::Decl { decl, .. } = key;
        self.data(&decl.pkg)
    }

    pub(crate) fn surface(
        &self,
        module: &crate::keyed::ModuleRef,
    ) -> Option<&[crate::keyed::ExportRow]> {
        let data = self.data(&module.pkg)?;
        let s = data.surface(module.module);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub(crate) fn resolve_export(
        &self,
        module: &crate::keyed::ModuleRef,
        name: rut_ir::IdentId,
    ) -> Option<&crate::keyed::ExportRow> {
        self.surface(module)?.iter().find(|e| e.name.id == name)
    }
}

/// The owners whose compiled data the closure must include for this
/// unit: direct deps, resolved import owners, and the prelude. A free
/// function over the graph's borrowed rows.
pub(crate) fn closure_from<'g>(
    deps: &[ReachedDep<'g>],
    imports: &ImportIndex,
    all: &[ReachedDep<'g>],
    root: &Spec,
) -> Vec<ReachedDep<'g>> {
    let mut reached: Vec<&PkgCompiledData> = Vec::new();
    let direct: Vec<Spec> = deps.iter().map(|d| d.pkg.clone()).collect();
    let mut seen: Vec<Spec> = direct.clone();
    for d in deps {
        reached.push(d.data);
    }
    // the owners of resolved import leaves (the import target node
    // is the graph index whose package owns the resolved row)
    for leaf in imports.source_leaves() {
        if let ImportTarget::Dep { graph_node, .. } = &leaf.target {
            if let Some(d) = all.iter().find(|d| d.graph_node == *graph_node) {
                if !seen.contains(&d.pkg) {
                    seen.push(d.pkg.clone());
                    reached.push(d.data);
                }
            }
        }
    }
    // the prelude is a virtual dep of every non-prelude unit
    for d in all {
        if d.kind == DepKind::Prelude && d.pkg != *root && !seen.contains(&d.pkg) {
            seen.push(d.pkg.clone());
            reached.push(d.data);
        }
    }
    // Every package reached is scanned for every key occurrence in
    // its compiled data, transitively over already-compiled data.
    let mut i = 0;
    while i < reached.len() {
        let data = reached[i];
        let mut pkgs = Vec::new();
        collect_data_pkgs(data, &mut pkgs);
        for pkg in pkgs {
            if seen.contains(&pkg) {
                continue;
            }
            if let Some(d) = all.iter().find(|d| d.pkg == pkg) {
                seen.push(pkg);
                reached.push(d.data);
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    for spec in seen {
        if direct.contains(&spec) {
            continue;
        }
        if let Some(d) = all.iter().find(|d| d.pkg == spec) {
            out.push(d.clone());
        }
    }
    // direct deps are boxes but not in the closure list itself
    out.sort_by_key(|a| a.graph_node);
    out
}

fn collect_key_pkg(key: &TypeKey, out: &mut Vec<Spec>) {
    match key {
        TypeKey::Fixed(_) | TypeKey::GenericParam(_) => {}
        TypeKey::Decl { decl, type_args } => {
            out.push(decl.pkg.clone());
            for a in type_args {
                collect_key_pkg(a, out);
            }
        }
        TypeKey::Array(e) | TypeKey::Opt(e) | TypeKey::Future(e) => collect_key_pkg(e, out),
        TypeKey::Map(k, v) => {
            collect_key_pkg(k, out);
            collect_key_pkg(v, out);
        }
        TypeKey::Tuple(ts) => ts.iter().for_each(|t| collect_key_pkg(t, out)),
        TypeKey::Fn { params, ret } => {
            params.iter().for_each(|t| collect_key_pkg(t, out));
            collect_key_pkg(ret, out);
        }
        TypeKey::IfaceObj(i) => collect_iface_pkg(i, out),
        TypeKey::CaptureCell { body, .. } => collect_body_pkg(body, out),
        TypeKey::Derived {
            source,
            iface,
            concrete,
        } => {
            collect_key_pkg(source, out);
            collect_iface_pkg(iface, out);
            collect_key_pkg(concrete, out);
        }
        TypeKey::Member {
            receiver, access, ..
        } => {
            collect_key_pkg(receiver, out);
            if let crate::keyed::MemberAccess::Method { type_args } = access {
                for a in type_args {
                    collect_key_pkg(a, out);
                }
            }
        }
    }
}

fn collect_iface_pkg(key: &IfaceKey, out: &mut Vec<Spec>) {
    let IfaceKey::Decl { decl, type_args } = key;
    out.push(decl.pkg.clone());
    for a in type_args {
        collect_key_pkg(a, out);
    }
}

fn collect_body_pkg(key: &BodyKey, out: &mut Vec<Spec>) {
    match key {
        BodyKey::Node { node, type_args } => {
            out.push(node.pkg.clone());
            for a in type_args {
                collect_key_pkg(a, out);
            }
        }
        BodyKey::HostFamily { of, .. } => out.push(of.pkg.clone()),
        BodyKey::EngineNative(_) => {}
    }
}

fn collect_node_pkg(key: &NodeKey, out: &mut Vec<Spec>) {
    out.push(key.pkg.clone());
}

fn collect_const_pkg(value: &ConstValue, out: &mut Vec<Spec>) {
    if let ConstValue::Type(k) = value {
        collect_key_pkg(k, out);
    }
}

fn collect_bound_pkg(b: &crate::keyed::BoundRow, out: &mut Vec<Spec>) {
    out.push(b.param.owner.pkg.clone());
    match &b.bound {
        BoundTarget::Iface(i) => collect_iface_pkg(i, out),
        BoundTarget::Type(t) => collect_key_pkg(t, out),
        BoundTarget::Union(ts) => ts.iter().for_each(|t| collect_key_pkg(t, out)),
    }
}

fn collect_ir_pkgs(ir: &TypedIr, out: &mut Vec<Spec>) {
    for p in &ir.params {
        collect_key_pkg(&p.ty, out);
    }
    for b in &ir.bindings {
        collect_key_pkg(&b.ty, out);
    }
    collect_key_pkg(&ir.ret, out);
    for n in &ir.nodes {
        collect_key_pkg(&n.ty, out);
        if let Some(e) = &n.expected {
            collect_key_pkg(e, out);
        }
        collect_kind_pkgs(&n.kind, out);
    }
}

fn collect_call_pkgs(call: &crate::typed::CallIr, out: &mut Vec<Spec>) {
    for t in &call.facts.type_args {
        collect_key_pkg(t, out);
    }
    for t in &call.facts.host_params {
        collect_key_pkg(t, out);
    }
    if let Some(t) = &call.facts.host_ret {
        collect_key_pkg(t, out);
    }
    match &call.target {
        CallTarget::Free { decl, type_args } => {
            collect_node_pkg(decl, out);
            for t in type_args {
                collect_key_pkg(t, out);
            }
        }
        CallTarget::Method(mk) => {
            collect_node_pkg(&mk.owner, out);
            collect_node_pkg(&mk.member, out);
            collect_key_pkg(&mk.receiver, out);
            for t in &mk.type_args {
                collect_key_pkg(t, out);
            }
            for t in &mk.sig.params {
                collect_key_pkg(t, out);
            }
            collect_key_pkg(&mk.sig.ret, out);
            for b in &mk.sig.requires {
                collect_bound_pkg(b, out);
            }
            if let Some(b) = &mk.body {
                collect_body_pkg(b, out);
            }
        }
        CallTarget::FnValue { fn_ty, .. } => collect_key_pkg(fn_ty, out),
        CallTarget::Interface { iface, .. } => collect_iface_pkg(iface, out),
        CallTarget::Host {
            decl, type_args, ..
        } => {
            collect_node_pkg(decl, out);
            for t in type_args {
                collect_key_pkg(t, out);
            }
        }
        CallTarget::Open {
            bound,
            receiver,
            method_type_args,
            ..
        } => {
            if let Some(b) = bound {
                match b {
                    BoundTarget::Iface(i) => collect_iface_pkg(i, out),
                    BoundTarget::Type(t) => collect_key_pkg(t, out),
                    BoundTarget::Union(ts) => ts.iter().for_each(|t| collect_key_pkg(t, out)),
                }
            }
            collect_key_pkg(receiver, out);
            for t in method_type_args {
                collect_key_pkg(t, out);
            }
        }
        CallTarget::Builtin(_) | CallTarget::Intrinsic(_) => {}
    }
}

fn collect_kind_pkgs(kind: &Kind, out: &mut Vec<Spec>) {
    use crate::typed::Kind;
    match kind {
        Kind::Block {
            stmts,
            tail,
            tail_if,
            ..
        } => {
            let _ = (stmts, tail, tail_if);
        }
        Kind::Lit { .. }
        | Kind::SelfExpr { .. }
        | Kind::Return { .. }
        | Kind::Break
        | Kind::Continue
        | Kind::ErrorStmt
        | Kind::ErrorExpr => {}
        Kind::Path { plan } => match plan {
            crate::typed::PathPlan::ConstBits { ty, decl, .. }
            | crate::typed::PathPlan::ConstStr { ty, decl, .. } => {
                collect_key_pkg(ty, out);
                collect_node_pkg(decl, out);
            }
            crate::typed::PathPlan::EnumNew { ty, .. } => collect_key_pkg(ty, out),
            crate::typed::PathPlan::FieldChain { hops, .. } => {
                for h in hops {
                    collect_key_pkg(&h.ty, out);
                }
            }
            crate::typed::PathPlan::FnValue { key } => collect_body_pkg(key, out),
            crate::typed::PathPlan::Local(_) | crate::typed::PathPlan::Defer => {}
        },
        Kind::Call { call } | Kind::Method { call, .. } => collect_call_pkgs(call, out),
        Kind::Field {
            recv_ty, field_ty, ..
        } => {
            collect_key_pkg(recv_ty, out);
            collect_key_pkg(field_ty, out);
        }
        Kind::Index { recv_ty, elem, .. } => {
            collect_key_pkg(recv_ty, out);
            collect_key_pkg(elem, out);
        }
        Kind::Assert { inner_ty, .. } => collect_key_pkg(inner_ty, out),
        Kind::Unary { .. } | Kind::Binary { .. } => {}
        Kind::Assign { target, .. } => match target {
            crate::typed::AssignTarget::Local { ty, .. } => collect_key_pkg(ty, out),
            crate::typed::AssignTarget::Chain { hops, last, .. } => {
                for h in hops {
                    collect_key_pkg(&h.ty, out);
                }
                collect_key_pkg(&last.ty, out);
            }
            crate::typed::AssignTarget::Field { ty, .. } => collect_key_pkg(ty, out),
            crate::typed::AssignTarget::IndexMap { key, val, .. } => {
                collect_key_pkg(key, out);
                collect_key_pkg(val, out);
            }
            crate::typed::AssignTarget::IndexSeq { elem, .. } => collect_key_pkg(elem, out),
            crate::typed::AssignTarget::Defer => {}
        },
        Kind::Lambda { child } | Kind::AsyncBlock { child } => {
            collect_node_pkg(&child.node, out);
            collect_ir_pkgs(&child.ir, out);
        }
        Kind::FStr { .. } => {}
        Kind::Record { sty, fields, .. } => {
            collect_key_pkg(sty, out);
            for f in fields {
                collect_key_pkg(&f.ty, out);
                if let Some(i) = &f.init {
                    collect_node_pkg(&i.field, out);
                    for t in &i.type_args {
                        collect_key_pkg(t, out);
                    }
                }
            }
        }
        Kind::Tuple { .. } => {}
        Kind::ArrayLit { elem, .. } => collect_key_pkg(elem, out),
        Kind::ArrayRepeat { elem, .. } => collect_key_pkg(elem, out),
        Kind::WhenExpr {
            result_ty, arms, ..
        }
        | Kind::When {
            result_ty, arms, ..
        } => {
            if let Some(t) = result_ty {
                collect_key_pkg(t, out);
            }
            for a in arms {
                for p in &a.pats {
                    if let crate::typed::PatternPlan::Lit { ty, scrut_ty, .. } = p {
                        collect_key_pkg(ty, out);
                        collect_key_pkg(scrut_ty, out);
                    } else if let crate::typed::PatternPlan::Enum { enum_ty, .. } = p {
                        collect_key_pkg(enum_ty, out);
                    }
                }
            }
        }
        Kind::IfExpr { .. } | Kind::IfStmt { .. } | Kind::While { .. } => {}
        Kind::ForOf { loop_bindings, .. } => {
            for (_, t) in loop_bindings {
                collect_key_pkg(t, out);
            }
        }
        Kind::ForC { binding, .. } => collect_key_pkg(&binding.1, out),
        Kind::Await { elem, .. } => collect_key_pkg(elem, out),
        Kind::Typeid { ty } => collect_key_pkg(ty, out),
        Kind::Cast { from, to, .. } => {
            collect_key_pkg(from, out);
            collect_key_pkg(to, out);
        }
        Kind::Let { ty, bindings, .. } => {
            collect_key_pkg(ty, out);
            for (_, t) in bindings {
                collect_key_pkg(t, out);
            }
        }
        Kind::ExprStmt { .. } => {}
    }
}

fn collect_data_pkgs(data: &PkgCompiledData, out: &mut Vec<Spec>) {
    for s in &data.surfaces {
        for e in &s.exports {
            match &e.target {
                ExportTarget::Decl(n) => collect_node_pkg(n, out),
                ExportTarget::Namespace(m) => out.push(m.pkg.clone()),
            }
            if let Some(g) = &e.gated {
                let _ = g;
            }
        }
    }
    for d in &data.decls {
        collect_node_pkg(&d.key, out);
        match &d.kind {
            crate::keyed::DeclSpec::Struct {
                fields,
                impls,
                crossable_impls,
                requires,
                methods,
                ..
            } => {
                for f in fields {
                    collect_node_pkg(&f.key, out);
                    collect_key_pkg(&f.ty, out);
                }
                for i in impls.iter().chain(crossable_impls) {
                    collect_iface_pkg(i, out);
                }
                for r in requires {
                    collect_bound_pkg(r, out);
                }
                for m in methods {
                    collect_node_pkg(m, out);
                }
            }
            crate::keyed::DeclSpec::Enum { .. } => {}
            crate::keyed::DeclSpec::Interface {
                base: _,
                args,
                methods,
                ..
            } => {
                for a in args {
                    collect_key_pkg(a, out);
                }
                for m in methods {
                    collect_node_pkg(m, out);
                }
            }
            crate::keyed::DeclSpec::Method {
                owner,
                params,
                ret,
                requires,
                ..
            } => {
                collect_node_pkg(owner, out);
                for p in params {
                    collect_key_pkg(p, out);
                }
                collect_key_pkg(ret, out);
                for r in requires {
                    collect_bound_pkg(r, out);
                }
            }
            crate::keyed::DeclSpec::Function {
                params,
                ret,
                requires,
                ..
            } => {
                for p in params {
                    collect_key_pkg(p, out);
                }
                collect_key_pkg(ret, out);
                for r in requires {
                    collect_bound_pkg(r, out);
                }
            }
            crate::keyed::DeclSpec::Const { ty, value } => {
                collect_key_pkg(ty, out);
                collect_const_pkg(value, out);
            }
            crate::keyed::DeclSpec::Alias { target } => match target {
                AliasTarget::Type(t) => collect_key_pkg(t, out),
                AliasTarget::Union(ts) => ts.iter().for_each(|t| collect_key_pkg(t, out)),
            },
        }
    }
    for t in &data.types {
        collect_key_pkg(&t.key, out);
    }
    for i in &data.ifaces {
        collect_iface_pkg(&i.key, out);
        for a in &i.desc.args {
            collect_key_pkg(a, out);
        }
        for m in &i.desc.methods {
            for p in &m.params {
                collect_key_pkg(p, out);
            }
            collect_key_pkg(&m.ret, out);
        }
    }
    for c in &data.consts {
        collect_const_pkg(&c.value, out);
    }
    for b in &data.bodies {
        collect_body_pkg(&b.key, out);
    }
    for s in &data.specializations {
        collect_node_pkg(&s.generic, out);
        for t in &s.type_args {
            collect_key_pkg(t, out);
        }
    }
    for h in &data.host_rows {
        collect_body_pkg(&h.key, out);
        collect_node_pkg(&h.decl, out);
        for p in &h.params {
            collect_key_pkg(p, out);
        }
        collect_key_pkg(&h.ret, out);
    }
    for tpl in &data.templates {
        collect_node_pkg(&tpl.decl, out);
        for p in &tpl.params {
            out.push(p.owner.pkg.clone());
        }
        collect_ir_pkgs(&tpl.ir, out);
    }
}
