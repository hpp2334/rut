//! The call dispatch and the member-method ladder (D8/D9/D10).

use super::super::*;
use crate::keyed::CallTarget;

impl<'a, 'b> Lowerer<'a, 'b> {
    pub(crate) fn key_of(&self, ty: TypeId) -> TypeKey {
        self.types.key_of(ty)
    }

    fn emit_make_future_reg(
        &mut self,
        func: u32,
        args: &[u16],
        fut_ty: TypeId,
        sp: ModuleFileSpan,
    ) -> TypeId {
        let dst = self.new_reg(fut_ty);
        let (argv_off, argc) = self.pool_args(args);
        self.emit(
            Op::MakeFuture {
                dst,
                func,
                argv_off,
                argc,
            },
            sp,
        );
        self.code.set_last_reg(dst);
        fut_ty
    }

    #[allow(clippy::too_many_arguments)] // the call shape's resolved facts
    pub(crate) fn emit_resolved_call(
        &mut self,
        fid: u32,
        recv_reg: Option<u16>,
        args: &[u16],
        is_async: bool,
        is_method: bool,
        takes_self: bool,
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let ty = self.ty(node_ty)?;
        if is_async {
            let all: Vec<u16>;
            let pooled = if is_method {
                let mut v = vec![recv_reg.unwrap_or(NOREG)];
                v.extend_from_slice(args);
                all = v;
                &all[..]
            } else {
                args
            };
            Ok(self.emit_make_future_reg(fid, pooled, ty, sp))
        } else {
            let dst = if ty == TY_NIL {
                None
            } else {
                Some(self.new_reg(ty))
            };
            let (argv_off, argc) = if is_method {
                if takes_self {
                    self.pool_recv_args(recv_reg.unwrap_or(NOREG), args)
                } else {
                    self.pool_args(args)
                }
            } else if takes_self && !args.is_empty() {
                self.pool_recv_args(args[0], &args[1..])
            } else {
                self.pool_args(args)
            };
            self.emit(
                rut_ir::ops::Op::Call {
                    func: fid,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp,
            );
            Ok(ty)
        }
    }

    pub(crate) fn lower_call(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        call: &CallIr,
        is_method: bool,
    ) -> TcResult<TypeId> {
        let sp = ir.span(node);
        let node_ty = ir.node(node).ty.clone();
        let mut recv_reg: Option<u16> = None;
        let mut recv_ty: Option<TypeId> = None;
        if let Some(recv) = &call.recv {
            let (reg, ty) = match recv {
                RecvIr::Local(local) => {
                    let place = self.place(*local)?;
                    match place {
                        BindingPlace::Cell { reg: _, ty, .. } => (self.read_local(place, sp)?, ty),
                        BindingPlace::Reg { reg, ty } => (reg, ty),
                    }
                }
                RecvIr::Expr(node) => {
                    let ty = self.lower_expr(ir, *node)?;
                    (self.code.last_reg(), ty)
                }
            };
            recv_reg = Some(reg);
            recv_ty = Some(ty);
        }
        for pre in &call.pre_args {
            let _ = self.lower_expr(ir, *pre)?;
        }
        let mut args: Vec<u16> = Vec::with_capacity(call.args.len());
        let mut arg_tys: Vec<TypeId> = Vec::with_capacity(call.args.len());
        if let CallTarget::Host {
            type_args,
            is_async,
            ..
        } = &call.target
        {
            if !*is_async && !type_args.is_empty() {
                for k in type_args {
                    let t = self.ty(k)?;
                    let c = self.konst(rut_ir::program::ConstVal::TypeId(t));
                    let r = self.new_reg(TY_U32);
                    self.emit(rut_ir::ops::Op::Const { dst: r, k: c }, sp);
                    args.push(r);
                }
            }
        }
        let mut fn_callee_reg: Option<u16> = None;
        if let CallTarget::FnValue { callee, .. } = &call.target {
            let t = self.lower_expr(ir, *callee)?;
            let _ = t;
            fn_callee_reg = Some(self.code.last_reg());
        }
        for a in &call.args {
            let t = self.lower_expr(ir, *a)?;
            args.push(self.code.last_reg());
            arg_tys.push(t);
        }
        match &call.target {
            CallTarget::Free { decl, type_args } => {
                self.lower_free_call(ir, node, call, decl, type_args, &args, &node_ty, sp)
            }
            CallTarget::Host { decl, is_async, .. } => {
                self.lower_host_call(ir, node, call, decl, *is_async, &args, &node_ty, sp)
            }
            CallTarget::Method(mk) => {
                if let Some(BodyKey::EngineNative(id)) = &mk.body {
                    return self.lower_engine_native(*id, recv_reg, &args, &arg_tys, &node_ty, sp);
                }
                let name = if let Kind::Method { name, .. } = &ir.node(node).kind {
                    *name
                } else {
                    self.member_target_name(&mk.member)
                        .unwrap_or(rut_ir::sym::ERR)
                };
                self.lower_member_call(
                    ir, node, call, mk, name, is_method, recv_reg, recv_ty, &args, &arg_tys,
                    &node_ty, sp,
                )
            }
            CallTarget::FnValue { .. } => {
                self.lower_fn_value_call(&node_ty, &args, fn_callee_reg, sp)
            }
            CallTarget::Builtin(op) => self.lower_builtin_call(
                ir,
                node,
                &op.symbol,
                recv_reg,
                recv_ty,
                &args,
                &arg_tys,
                &call.facts,
                &node_ty,
                sp,
            ),
            CallTarget::Interface {
                iface,
                method,
                method_name,
            } => {
                let _ = method_name;
                self.lower_interface_call(
                    ir, node, call, iface, *method, recv_reg, &args, &node_ty, sp,
                )
            }
            CallTarget::Intrinsic(id) => {
                self.lower_intrinsic_free_id(*id, &call.facts.type_args, &args, &node_ty, sp)
            }
            CallTarget::Open {
                bound: _,
                method,
                receiver,
                method_type_args,
            } => {
                let rt = self.ty(receiver)?;
                let mk = {
                    let mut ctx = self.place_ctx();
                    ctx.member(rt, *method, method_type_args)
                };
                if let Some(mk) = mk {
                    if let Some(BodyKey::EngineNative(id)) = &mk.body {
                        return self
                            .lower_engine_native(*id, recv_reg, &args, &arg_tys, &node_ty, sp);
                    }
                    return self.lower_member_call(
                        ir, node, call, &mk, *method, is_method, recv_reg, recv_ty, &args,
                        &arg_tys, &node_ty, sp,
                    );
                }
                // D9 builtin receivers (`i32.wrapping_mul`, `str.len`,
                // `[T].push`, `map.get`, float math) — the open target
                // after substituting a bound parameter resolves through
                // the same builtin ladder the concrete call lowers by.
                if matches!(
                    self.types.table().kind(rt),
                    TyKind::Prim(_)
                        | TyKind::Str
                        | TyKind::Bytes
                        | TyKind::Array { .. }
                        | TyKind::Map { .. }
                ) && recv_reg.is_some()
                {
                    return self.lower_builtin_call(
                        ir,
                        node,
                        method,
                        recv_reg,
                        Some(rt),
                        &args,
                        &arg_tys,
                        &call.facts,
                        &node_ty,
                        sp,
                    );
                }
                if let TyKind::IfaceObj { iface_id, .. } = *self.types.table().kind(rt) {
                    let desc = self.types.iface(iface_id).clone();
                    if let Some(midx) = desc.methods.iter().position(|m| m.name.id == *method) {
                        if let Some(iface) = self.types.iface_key(iface_id).cloned() {
                            return self.lower_interface_call(
                                ir,
                                node,
                                call,
                                &iface,
                                midx as u16,
                                recv_reg,
                                &args,
                                &node_ty,
                                sp,
                            );
                        }
                    }
                }
                Err(())
            }
        }
    }

    fn member_target_name(&self, member: &crate::keyed::NodeKey) -> TcResult<rut_ir::IdentId> {
        if let Some(entry) = self.build.decl(member) {
            return Ok(entry.name.id);
        }
        if let Some(d) = self.inputs.data(&member.pkg).and_then(|d| d.decl(member)) {
            return Ok(d.name.id);
        }
        Err(())
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_member_call(
        &mut self,
        ir: &TypedIr,
        node: IrNode,
        call: &CallIr,
        mk: &crate::keyed::MemberKey,
        _name: rut_ir::IdentId,
        is_method: bool,
        recv_reg: Option<u16>,
        _recv_ty: Option<TypeId>,
        args: &[u16],
        _arg_tys: &[TypeId],
        node_ty: &TypeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = (ir, node);
        let Some(key) = &mk.body else {
            return Err(());
        };
        let fid = self.body_fid(key, sp)?;
        let is_async = call.facts.is_async || mk.sig.is_async;
        self.emit_resolved_call(
            fid,
            recv_reg,
            args,
            is_async,
            is_method,
            mk.sig.takes_self,
            node_ty,
            sp,
        )
    }
}

pub(crate) fn opt_reg(dst: Option<u16>) -> u16 {
    dst.unwrap_or(NOREG)
}

pub(crate) fn member_name_text(
    scope: &crate::pkg::scope::PkgScope<'_>,
    inputs: &crate::graph::CompileInputs<'_>,
    build: &crate::pkg::build::Build<'_>,
    name: IdentId,
) -> String {
    // The label is carried by declarations/fields/methods, never
    // read back out of the interner.
    for d in build.decls() {
        if d.name.id == name {
            return d.name.text.to_string();
        }
        if let DeclSpec::Struct { fields, .. } = &d.kind {
            if let Some(f) = fields.iter().find(|f| f.name.id == name) {
                return f.name.text.to_string();
            }
        }
        if let DeclSpec::Method { .. } = &d.kind {
            if d.name.id == name {
                return d.name.text.to_string();
            }
        }
    }
    for dep in inputs.deps.iter().chain(inputs.closure.iter()) {
        for d in &dep.data.decls {
            if d.name.id == name {
                return d.name.text.to_string();
            }
            if let DeclSpec::Struct { fields, .. } = &d.kind {
                if let Some(f) = fields.iter().find(|f| f.name.id == name) {
                    return f.name.text.to_string();
                }
            }
        }
    }
    for f in scope.foreign_inherents() {
        if let Some(m) = f.methods.iter().find(|m| m.name.id == name) {
            return m.name.text.to_string();
        }
    }
    "unknown member".to_string()
}
