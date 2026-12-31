//! Body collection and placement: typed IR is retained as the canonical
//! emit source (no bytecode lowering here). The collector walks each
//! body's typed IR to discover its nested lambda/async child bodies,
//! field-initializer specializations and referenced body keys, laying a
//! keyed body slot for every one. Placement (`place`) is the crossing
//! and key-placement door beside it.

mod place;

use crate::vocab::types::{FieldInfo, FieldVis, TyKind, TypeId};

use crate::keyed::{BodyCode, BodyKey, CallTarget, HostBodyCode, IntrinsicTable, NodeKey, TypeKey};
use crate::pkg::state::TcResult;
use crate::pkg::Compile;
use crate::session::files::ModuleFileSpan;
use crate::typed::{AssignTarget, CallIr, ChildIr, IrNode, Kind, PathPlan, RecvIr, TypedIr};

/// The local body signature used by the pipeline/collector.
pub(crate) struct FuncShape {
    pub(crate) name: Box<str>,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) n_captures: u32,
}

impl Compile<'_> {
    /// Build the local shape of a root body from its typed IR.
    pub(crate) fn root_shape(&self, key: &BodyKey, ir: &TypedIr) -> TcResult<FuncShape> {
        let params = ir
            .params
            .iter()
            .map(|p| {
                if let TypeKey::Fixed(id) = p.ty {
                    Ok(id)
                } else {
                    self.types.lookup_key(&p.ty).ok_or(())
                }
            })
            .collect::<TcResult<Vec<TypeId>>>()?;
        let ret = match &ir.ret {
            TypeKey::Fixed(id) => *id,
            k => self.types.lookup_key(k).ok_or(())?,
        };
        let name: Box<str> = match key {
            BodyKey::Node { node, .. } => self
                .decl(node)
                .map(|d| d.name.text.clone())
                .unwrap_or_else(|| "body".into()),
        };
        Ok(FuncShape {
            name,
            params,
            ret,
            n_captures: 0,
        })
    }

    /// Retain one body's typed IR in its keyed body slot, then discover
    /// every nested body it references.
    pub(crate) fn lower_body(
        &mut self,
        key: BodyKey,
        ir: &TypedIr,
        shape: FuncShape,
    ) -> TcResult<crate::keyed::LocalBody> {
        let BodyKey::Node { node, .. } = &key;
        let node = node.clone();
        let body_key = key.clone();
        let mut ir = ir.clone();
        self.resolve_open_calls(&mut ir);
        let mut norm = |k: TypeKey| self.resolve_closed_member_key(&k);
        ir.map_type_keys(&mut norm);
        let body_span = ir.span(ir.body);
        let bindings = ir.bindings.clone();
        let captured = crate::typed::captures::captured_bindings(&ir);
        self.in_owner(node.pkg, node.module, Some(key), |this| {
            for b in &bindings {
                if !captured.contains(&b.binding) {
                    continue;
                }
                let key = TypeKey::CaptureCell {
                    body: body_key.clone(),
                    binding: b.binding,
                };
                if this.types.lookup_key(&key).is_some() {
                    continue;
                }
                let ty = this.ty_of_key(&b.ty, body_span)?;
                let kind = TyKind::Struct {
                    fields: vec![FieldInfo {
                        name: b.name.clone(),
                        ty,
                        vis: FieldVis::Pub,
                        is_const: false,
                    }],
                };
                let cname = crate::vocab::Name::new(
                    rut_ast::sym::CELL,
                    format!("#cell@{}@{}", b.name.text, b.binding.0),
                );
                this.types.intern_row(kind, key, cname);
            }
            let slot = this.build.define_body(
                body_key.clone(),
                BodyCode::Rut(crate::keyed::RutBody {
                    name: shape.name,
                    ir: ir.clone(),
                    params: shape.params,
                    ret: shape.ret,
                    n_captures: shape.n_captures,
                }),
            );
            let mut scan = Scan { compile: this };
            scan.ir(&ir, ir.body)?;
            Ok(slot)
        })
    }

    fn ensure_child_body(&mut self, child: &ChildIr) -> TcResult<()> {
        let child_key = match &self.body {
            Some(BodyKey::Node { type_args, .. }) => BodyKey::Node {
                node: child.node.clone(),
                type_args: type_args.clone(),
            },
            None => BodyKey::Node {
                node: child.node.clone(),
                type_args: Vec::new(),
            },
        };
        if self.build.body_defined(&child_key) {
            return Ok(());
        }
        let name: Box<str> = match child.node.node.kind {
            rut_ast::NodeKindId::AsyncBlock | rut_ast::NodeKindId::Block => {
                format!("async@{}", child.node.node.idx).into()
            }
            _ => format!("lambda@{}", child.node.node.idx).into(),
        };
        let params = child
            .ir
            .params
            .iter()
            .map(|p| match &p.ty {
                TypeKey::Fixed(id) => Ok(*id),
                k => self.types.lookup_key(k).ok_or(()),
            })
            .collect::<TcResult<Vec<TypeId>>>()?;
        let ret = match &child.ir.ret {
            TypeKey::Fixed(id) => *id,
            k => self.types.lookup_key(k).ok_or(())?,
        };
        self.lower_body(
            child_key,
            &child.ir,
            FuncShape {
                name,
                params,
                ret,
                n_captures: 0,
            },
        )?;
        Ok(())
    }

    /// Resolve `CallTarget::Open` calls after template substitution and
    /// before the typed IR is retained for linking: concrete struct methods
    /// become `Method`, interface-object receivers become `Interface`, and
    /// builtin receivers stay `Open` for the backend's builtin ladder.
    fn resolve_open_calls(&mut self, ir: &mut TypedIr) {
        for n in &mut ir.nodes {
            match &mut n.kind {
                Kind::Call { call } | Kind::Method { call, .. } => {
                    let replacement = match &call.target {
                        CallTarget::Open {
                            method,
                            receiver,
                            method_type_args,
                            ..
                        } => {
                            let method = method.clone();
                            let receiver = receiver.clone();
                            let mta = method_type_args.clone();
                            self.resolve_open_target(&receiver, &method, &mta)
                        }
                        _ => None,
                    };
                    if let Some(t) = replacement {
                        call.target = t;
                    }
                }
                Kind::Lambda { child } | Kind::AsyncBlock { child } => {
                    self.resolve_open_calls(&mut child.ir);
                }
                _ => {}
            }
        }
    }

    fn resolve_open_target(
        &mut self,
        receiver: &TypeKey,
        method: &crate::vocab::Name,
        method_type_args: &[TypeKey],
    ) -> Option<CallTarget> {
        let rt = self.types.lookup_key(receiver)?;
        if let Some(mk) = self.member(rt, method, method_type_args) {
            return Some(CallTarget::Method(mk));
        }
        let kind = self.types.table().kind(rt).clone();
        match kind {
            TyKind::Prim(_)
            | TyKind::Str
            | TyKind::Bytes
            | TyKind::Array { .. }
            | TyKind::Map { .. } => None,
            TyKind::IfaceObj { iface_id, .. } => {
                let desc = self.types.iface(iface_id).clone();
                let midx = desc.methods.iter().position(|m| m.name.id == method.id)?;
                let iface = self.types.iface_key(iface_id)?.clone();
                Some(CallTarget::Interface {
                    iface,
                    method: midx as u16,
                    method_name: desc.methods[midx].name.clone(),
                })
            }
            _ => None,
        }
    }

    fn intrinsic_id_of_member(
        &self,
        mk: &crate::keyed::MemberKey,
    ) -> Option<crate::keyed::IntrinsicId> {
        let entry = self.build.decl(&mk.member).or_else(|| {
            self.inputs
                .data(&mk.member.pkg)
                .and_then(|d| d.decl(&mk.member))
        })?;
        match &entry.kind {
            crate::keyed::DeclSpec::Method {
                native: Some(id), ..
            } => Some(*id),
            _ => None,
        }
    }

    fn synth_engine_intrinsic(
        &mut self,
        id: crate::keyed::IntrinsicId,
        member: &NodeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<u32> {
        let e = IntrinsicTable::get().entry(id).ok_or(())?;
        let key = BodyKey::Node {
            node: member.clone(),
            type_args: Vec::new(),
        };
        if self.build.body_defined(&key) {
            return Ok(self.build.body_slot(key).0);
        }
        let params_ids = e
            .params
            .iter()
            .map(|k| self.resolve_wire_key(k, sp))
            .collect::<TcResult<Vec<TypeId>>>()?;
        let ret_id = self.resolve_wire_key(&e.ret, sp)?;
        let host_key = crate::session::HostKey::builtin(&member.pkg, e.runtime_leaf);
        let slot = self.build.body_slot(key.clone()).0;
        self.build.define_body(
            key,
            BodyCode::Host(HostBodyCode {
                host_key,
                params: params_ids,
                ret: ret_id,
            }),
        );
        Ok(slot)
    }

    fn resolve_wire_key(&mut self, key: &TypeKey, sp: ModuleFileSpan) -> TcResult<TypeId> {
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        if let Some(id) = self.types.lookup_key(key) {
            return Ok(id);
        }
        match self.place(key, sp) {
            Ok(id) => Ok(id),
            Err(e) => {
                let _ = e.record(self, sp);
                Err(())
            }
        }
    }

    fn ty_of_key(&mut self, key: &TypeKey, sp: ModuleFileSpan) -> TcResult<TypeId> {
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        if let Some(id) = self.types.lookup_key(key) {
            return Ok(id);
        }
        match self.place(key, sp) {
            Ok(id) => Ok(id),
            Err(e) => {
                let _ = e.record(self, sp);
                Err(())
            }
        }
    }
}

struct Scan<'a, 'b> {
    compile: &'b mut Compile<'a>,
}

impl Scan<'_, '_> {
    fn ir(&mut self, ir: &TypedIr, node: IrNode) -> TcResult<()> {
        let data = ir.node(node);
        let sp = ir.span(node);
        self.kind(ir, &data.kind, sp)
    }

    fn kind(&mut self, ir: &TypedIr, kind: &Kind, sp: ModuleFileSpan) -> TcResult<()> {
        use Kind::*;
        match kind {
            Block {
                stmts,
                tail,
                tail_if,
                ..
            } => {
                for s in stmts {
                    self.ir(ir, *s)?;
                }
                if let Some(t) = tail {
                    self.ir(ir, *t)?;
                }
                if let Some(t) = tail_if {
                    self.ir(ir, *t)?;
                }
            }
            Lit { .. } | Typeid { .. } | Break | Continue | ErrorExpr | ErrorStmt => {}
            RuntimeIntrinsic { .. } => {}
            Path { plan } | SelfExpr { plan } => self.plan(plan, sp)?,
            Call { call } => self.call(ir, call, sp)?,
            Method { call, .. } => self.call(ir, call, sp)?,
            Field { recv, .. } => self.ir(ir, *recv)?,
            Index { recv, idx, .. } => {
                self.ir(ir, *recv)?;
                self.ir(ir, *idx)?;
            }
            Assert { operand, .. } | Unary { operand, .. } | Cast { operand, .. } => {
                self.ir(ir, *operand)?;
            }
            Binary { lhs, rhs, .. } => {
                self.ir(ir, *lhs)?;
                self.ir(ir, *rhs)?;
            }
            Assign { target, value, .. } => {
                match target {
                    AssignTarget::Local { .. }
                    | AssignTarget::Chain { .. }
                    | AssignTarget::Defer => {}
                    AssignTarget::Field { recv, .. } => self.ir(ir, *recv)?,
                    AssignTarget::IndexMap { recv, idx, .. }
                    | AssignTarget::IndexSeq { recv, idx, .. } => {
                        self.ir(ir, *recv)?;
                        self.ir(ir, *idx)?;
                    }
                }
                if let Some(v) = value {
                    self.ir(ir, *v)?;
                }
            }
            Lambda { child } | AsyncBlock { child } => {
                self.compile.ensure_child_body(child)?;
            }
            FStr { parts } => {
                for p in parts {
                    if let crate::typed::FStrPart::Interpolation(n) = p {
                        self.ir(ir, *n)?;
                    }
                }
            }
            Record {
                fields, entries, ..
            } => {
                for f in fields {
                    if let Some(v) = f.value {
                        self.ir(ir, v)?;
                    }
                    if let Some(init) = &f.init {
                        let key = BodyKey::Node {
                            node: init.field.clone(),
                            type_args: init.type_args.clone(),
                        };
                        self.compile.body_fid(&key, sp)?;
                    }
                }
                for e in entries {
                    self.ir(ir, e.key)?;
                    self.ir(ir, e.val)?;
                }
            }
            Tuple { elems } | ArrayLit { elems, .. } => {
                for e in elems {
                    self.ir(ir, *e)?;
                }
            }
            ArrayRepeat { value, count, .. } => {
                self.ir(ir, *value)?;
                self.ir(ir, *count)?;
            }
            WhenExpr { scrut, arms, .. } | When { scrut, arms, .. } => {
                self.ir(ir, *scrut)?;
                for a in arms {
                    self.ir(ir, a.body)?;
                }
            }
            IfExpr { cond, rest, .. } | IfStmt { cond, rest, .. } => {
                self.ir(ir, *cond)?;
                for n in rest {
                    self.ir(ir, *n)?;
                }
            }
            Await { operand, .. } => self.ir(ir, *operand)?,
            Let { init, .. } => self.ir(ir, *init)?,
            While { cond, body, .. } => {
                self.ir(ir, *cond)?;
                self.ir(ir, *body)?;
            }
            ForOf { iter, body, .. } => {
                self.ir(ir, *iter)?;
                self.ir(ir, *body)?;
            }
            ForC {
                init,
                cond,
                update,
                body,
                ..
            } => {
                self.ir(ir, *init)?;
                self.ir(ir, *cond)?;
                self.ir(ir, *update)?;
                self.ir(ir, *body)?;
            }
            Return { value } => {
                if let Some(v) = value {
                    self.ir(ir, *v)?;
                }
            }
            ExprStmt { expr } => self.ir(ir, *expr)?,
        }
        Ok(())
    }

    fn plan(&mut self, plan: &PathPlan, sp: ModuleFileSpan) -> TcResult<()> {
        if let PathPlan::FnValue { key } = plan {
            self.compile.body_fid(key, sp)?;
        }
        Ok(())
    }

    fn call(&mut self, ir: &TypedIr, call: &CallIr, sp: ModuleFileSpan) -> TcResult<()> {
        if let Some(recv) = &call.recv {
            match recv {
                RecvIr::Local(_) => {}
                RecvIr::Expr(n) => self.ir(ir, *n)?,
            }
        }
        if let crate::keyed::CallTarget::FnValue { callee, .. } = &call.target {
            self.ir(ir, *callee)?;
        }
        for n in &call.pre_args {
            self.ir(ir, *n)?;
        }
        for n in &call.args {
            self.ir(ir, *n)?;
        }
        use crate::keyed::CallTarget;
        match &call.target {
            CallTarget::Free { decl, type_args } => {
                let key = BodyKey::Node {
                    node: decl.clone(),
                    type_args: type_args.clone(),
                };
                self.compile.body_fid(&key, sp)?;
            }
            CallTarget::Host { decl, .. } => {
                let key = BodyKey::Node {
                    node: decl.clone(),
                    type_args: Vec::new(),
                };
                self.compile.body_fid(&key, sp)?;
            }
            CallTarget::Method(mk) => {
                if let Some(id) = self.compile.intrinsic_id_of_member(mk) {
                    self.compile.synth_engine_intrinsic(id, &mk.member, sp)?;
                } else if let Some(key) = &mk.body {
                    self.compile.body_fid(key, sp)?;
                }
            }
            CallTarget::Open {
                method,
                receiver,
                method_type_args,
                ..
            } => {
                let rt = self.compile.ty_of_key(receiver, sp)?;
                if let Some(mk) = self.compile.member(rt, method, method_type_args) {
                    if let Some(id) = self.compile.intrinsic_id_of_member(&mk) {
                        self.compile.synth_engine_intrinsic(id, &mk.member, sp)?;
                    } else if let Some(key) = &mk.body {
                        self.compile.body_fid(key, sp)?;
                    }
                }
            }
            CallTarget::FnValue { .. }
            | CallTarget::Interface { .. }
            | CallTarget::Builtin(_)
            | CallTarget::Intrinsic(_) => {}
        }
        Ok(())
    }
}
