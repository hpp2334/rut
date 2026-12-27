//! Lowering: typed IR in, code out (K8) — the one emitter. The walk
//! typechecks and records typed IR; `lower::body` lowers a body to its
//! `FuncCode`.

use rut_ir::ops::{Op, Reg, NOREG};
use rut_ir::program::{ConstVal, FuncCode};
use rut_ir::types::*;
use rut_ir::Interner;
use std::collections::HashMap;

use crate::graph::CompileInputs;
use crate::host::HostRows;
use crate::identity::Spec;
use crate::keyed::{BodyKey, DeclSpec, PlaceError, TypeKey};
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::lower::place::PlaceCtx;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{TcResult, TypeAsker, Types};
use crate::session::files::ModuleFileSpan;
use crate::typed::*;
use rut_ir::IdentId;

pub(crate) use code::FuncShape;
use code::{Code, Pools};
use flow::Flow;

#[path = "async/mod.rs"]
mod async_ops;
mod call;
mod code;
mod expr;
mod flow;
mod frame;
mod lambda;
mod opt;
pub(crate) mod place;
mod stmt;

pub(crate) use code::{binding_name, positions_of, root_shape};
pub(crate) use frame::{BindingPlace, Frames};

/// The lowering capsule: one body's private registers/flags and its
/// frames, over the compile's shared type table, build sink and graph
/// capability.
pub(crate) struct Lowerer<'a, 'b> {
    scope: &'b PkgScope<'a>,
    types: &'b mut Types,
    build: &'b mut Build<'a>,
    names: &'b mut Interner,
    inputs: &'b CompileInputs<'a>,
    hosts: &'b mut HostRows,
    positions: HashMap<(u32, u32), (u32, u32)>,
    code: Code,
    flow: Flow,
    frames: &'b mut Frames,
    body_key: BodyKey,
    owner: crate::identity::Spec,
    owner_module: ModuleId,
}

impl<'a, 'b> Lowerer<'a, 'b> {
    #[allow(clippy::too_many_arguments)] // the lowerer's borrowed inputs
    fn new(
        scope: &'b PkgScope<'a>,
        names: &'b mut Interner,
        types: &'b mut Types,
        build: &'b mut Build<'a>,
        inputs: &'b CompileInputs<'a>,
        hosts: &'b mut HostRows,
        positions: HashMap<(u32, u32), (u32, u32)>,
        frames: &'b mut Frames,
        body_key: BodyKey,
        at: ModuleFileSpan,
        owner: crate::identity::Spec,
        owner_module: ModuleId,
    ) -> Lowerer<'a, 'b> {
        Lowerer {
            scope,
            types,
            build,
            names,
            inputs,
            hosts,
            positions,
            code: Code::new(),
            flow: Flow::at(at),
            frames,
            body_key,
            owner,
            owner_module,
        }
    }

    fn current_type_args(&self) -> Vec<TypeKey> {
        match &self.body_key {
            BodyKey::Node { type_args, .. } => type_args.clone(),
            _ => Vec::new(),
        }
    }

    /// Resolve a body key to its local body id through the template
    /// specializer / keyed slot.
    pub(crate) fn body_fid(&mut self, key: &BodyKey, at: ModuleFileSpan) -> TcResult<u32> {
        let mut ctx = self.place_ctx();
        crate::pkg::templates::body_fid(&mut ctx, key, at)
    }

    pub(crate) fn place_ctx(&mut self) -> PlaceCtx<'a, '_> {
        PlaceCtx {
            inputs: self.inputs,
            scope: self.scope,
            types: self.types,
            names: self.names,
            pkg: self.scope.own_spec().clone(),
            owner: self.owner.clone(),
            owner_module: self.owner_module,
            body: Some(self.body_key.clone()),
            hosts: self.hosts,
            build: self.build,
        }
    }

    fn ty(&mut self, key: &TypeKey) -> TcResult<TypeId> {
        if let TypeKey::Fixed(id) = key {
            return Ok(*id);
        }
        if let Some(id) = self.types.lookup_key(key) {
            return Ok(id);
        }
        if matches!(key, TypeKey::Member { .. }) {
            let mut ctx = self.place_ctx();
            return match crate::pkg::state::Types::place(&mut ctx, key, ModuleFileSpan::NONE) {
                Ok(id) => Ok(id),
                Err(e) => e.record(&mut ctx, ModuleFileSpan::NONE).map(|_| TY_ERR),
            };
        }
        Err(())
    }

    fn key(&self, ty: TypeId) -> TypeKey {
        self.types.key_of(ty)
    }

    fn new_reg(&mut self, ty: TypeId) -> u16 {
        self.code.alloc_reg(ty)
    }

    fn emit(&mut self, op: Op, sp: ModuleFileSpan) {
        self.code.push_op(op, sp);
    }

    fn pool_args(&mut self, a: &[u16]) -> (u32, u16) {
        self.code.intern_args(a)
    }

    fn pool_recv_args(&mut self, recv: u16, a: &[u16]) -> (u32, u16) {
        self.code.intern_recv_args(recv, a)
    }

    fn konst(&mut self, v: ConstVal) -> u32 {
        self.build.konst(v).0
    }

    fn konst_module(&mut self, decl: crate::keyed::NodeKey, v: ConstVal) -> u32 {
        self.build.konst_module(decl, v).0
    }

    fn mov_slot(&mut self, dst: u16, src: u16, ty: TypeId, sp: ModuleFileSpan) {
        if self.types.table().is_ref(ty) {
            self.emit(Op::MovRef { dst, src }, sp);
        } else {
            self.emit(Op::Mov { dst, src }, sp);
        }
    }

    fn coerce_to(&mut self, t: TypeId, to: TypeId, reg: u16, sp: ModuleFileSpan) -> u16 {
        if t != to {
            if let TyKind::Opt { elem } = self.types.table().kind(to).clone() {
                if elem == t {
                    let dst = self.new_reg(to);
                    self.emit(
                        Op::MakeOpt {
                            dst,
                            src: reg,
                            ty: to,
                        },
                        sp,
                    );
                    return dst;
                }
            }
        }
        reg
    }

    fn place(&self, local: LocalRef) -> TcResult<BindingPlace> {
        self.frames.try_place(local).copied().ok_or(())
    }

    fn read_local(&mut self, place: BindingPlace, sp: ModuleFileSpan) -> TcResult<u16> {
        match place {
            BindingPlace::Cell { reg, ty, .. } => {
                let d = self.new_reg(ty);
                let repr = self.types.table().repr_of(ty);
                self.emit(
                    Op::GetF {
                        dst: d,
                        obj: reg,
                        field: 0,
                        repr,
                    },
                    sp,
                );
                Ok(d)
            }
            BindingPlace::Reg { reg, ty } => {
                let d = self.new_reg(ty);
                self.mov_slot(d, reg, ty, sp);
                Ok(d)
            }
        }
    }

    fn write_local(&mut self, place: BindingPlace, val: u16, sp: ModuleFileSpan) {
        match place {
            BindingPlace::Cell { reg, ty, .. } => {
                let repr = self.types.table().repr_of(ty);
                self.emit(
                    Op::SetF {
                        obj: reg,
                        field: 0,
                        val,
                        repr,
                    },
                    sp,
                );
            }
            BindingPlace::Reg { reg, ty } => {
                self.mov_slot(reg, val, ty, sp);
            }
        }
    }

    fn bind_local(
        &mut self,
        binding: crate::keyed::BindingId,
        name: rut_ir::Name,
        ty: TypeId,
        reg: u16,
        sp: ModuleFileSpan,
    ) {
        if let Some(cty) = self.cell_for(binding, name, ty) {
            let crec = self.new_reg(cty);
            let (argv_off, argc) = self.pool_args(&[reg]);
            self.emit(
                Op::MakeRecord {
                    dst: crec,
                    ty: cty,
                    argv_off,
                    argc,
                },
                sp,
            );
            self.frames.bind(
                binding,
                BindingPlace::Cell {
                    reg: crec,
                    cell: cty,
                    ty,
                },
            );
        } else {
            self.frames.bind(binding, BindingPlace::Reg { reg, ty });
        }
    }

    fn emit_null(&mut self, sp: ModuleFileSpan) -> u16 {
        let dst = self.new_reg(TY_OPAQUE);
        self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
        dst
    }

    fn deref_one(&mut self, ty: TypeId, reg: u16, sp: ModuleFileSpan) -> TcResult<(TypeId, u16)> {
        match self.types.table().kind(ty).clone() {
            TyKind::Opt { elem } => {
                let d = self.new_reg(elem);
                let repr = self.types.table().repr_of(elem);
                self.emit(
                    Op::GetF {
                        dst: d,
                        obj: reg,
                        field: 0,
                        repr,
                    },
                    sp,
                );
                Ok((elem, d))
            }
            _ => Err(()),
        }
    }

    fn new_label(&mut self) -> u32 {
        self.code.new_lab()
    }

    fn bind(&mut self, l: u32) {
        self.code.bind_lab(l);
    }

    fn jmp(&mut self, l: u32) {
        self.code.emit_jmp(l, self.flow.span());
    }

    fn br(&mut self, cond: u16, then_l: u32, else_l: u32) {
        let sp = self.flow.span();
        self.code.emit_br(cond, then_l, else_l, sp);
    }

    fn folded_cond(&self, cond_reg: u16) -> Option<u64> {
        self.code.folded_cond(cond_reg)
    }

    fn lower_expr(&mut self, ir: &TypedIr, node: IrNode) -> TcResult<TypeId> {
        let data = ir.node(node);
        let kind = data.kind.clone();
        let expected_key = data.expected.clone();
        let sp = ir.span(node);
        self.flow.set_span(sp);
        let mut t = self.lower_form(ir, node, &kind)?;
        if let Some(e_key) = expected_key {
            let e = self.ty(&e_key)?;
            if e != t {
                loop {
                    let step = match (
                        self.types.table().kind(t).clone(),
                        self.types.table().kind(e).clone(),
                    ) {
                        (TyKind::Opt { elem }, _) if elem == e => return Err(()),
                        (_, TyKind::Opt { elem }) if elem == t => {
                            let src = self.code.last_reg();
                            let dst = self.new_reg(e);
                            self.emit(Op::MakeOpt { dst, src, ty: e }, sp);
                            Some(e)
                        }
                        _ => None,
                    };
                    match step {
                        Some(nt) => t = nt,
                        None => break,
                    }
                }
            }
        }
        Ok(t)
    }

    fn lower_form(&mut self, ir: &TypedIr, node: IrNode, kind: &Kind) -> TcResult<TypeId> {
        match kind {
            Kind::Block { .. } => self.lower_block_expr(ir, node),
            Kind::Lit { lit } => self.lower_lit(lit, ir.node(node).ty.clone(), ir.span(node)),
            Kind::Path { plan } => self.lower_path(ir, node, plan, false),
            Kind::SelfExpr { plan, is_ty } => self.lower_path(ir, node, plan, *is_ty),
            Kind::Call { call } => self.lower_call(ir, node, call, false),
            Kind::Method { call, name } => {
                let _ = name;
                self.lower_call(ir, node, call, true)
            }
            Kind::Field {
                recv,
                recv_ty,
                name,
                index,
                field_ty,
            } => self.lower_field(ir, node, *recv, *index, field_ty, recv_ty, *name),
            Kind::Index {
                recv,
                idx,
                recv_ty,
                map,
                slice,
                elem,
            } => self.lower_index(ir, node, *recv, *idx, recv_ty, *map, *slice, elem),
            Kind::Assert { operand, inner_ty } => {
                let _ = inner_ty;
                let t = self.lower_expr(ir, *operand)?;
                let (ty, _) = self.deref_one(t, self.code.last_reg(), ir.span(node))?;
                Ok(ty)
            }
            Kind::Unary { op, operand } => self.lower_unary(ir, node, *op, *operand),
            Kind::Binary { op, lhs, rhs } => self.lower_binary(ir, node, *op, *lhs, *rhs),
            Kind::Assign {
                op,
                target,
                value,
                acc_parts: _,
            } => {
                self.lower_assign(ir, node, *op, target, *value)?;
                Ok(TY_NIL)
            }
            Kind::Lambda { child } => self.lower_lambda(ir, node, child),
            Kind::FStr { parts } => self.lower_fstr(ir, node, parts),
            Kind::Record {
                sty,
                fields,
                entries,
                is_map,
            } => self.lower_record(ir, node, sty, fields, entries, *is_map),
            Kind::Tuple { elems } => self.lower_tuple(ir, node, elems),
            Kind::ArrayLit { elems, elem } => self.lower_array_lit(ir, node, elems, elem),
            Kind::ArrayRepeat {
                value,
                count,
                elem,
                zero_fill,
            } => self.lower_array_repeat(ir, node, *value, *count, elem, *zero_fill),
            Kind::WhenExpr {
                scrut,
                result_ty,
                arms,
            } => self.lower_when(ir, node, *scrut, result_ty.as_ref(), arms, false),
            Kind::IfExpr {
                cond,
                rest,
                has_else,
            } => self.lower_if_expr(ir, node, *cond, rest, *has_else),
            Kind::Await { operand, elem } => self.lower_await(ir, node, *operand, elem),
            Kind::AsyncBlock { child, .. } => self.lower_async_block(ir, node, child),
            Kind::Typeid { ty } => {
                let t = self.ty(ty)?;
                let dst = self.new_reg(TY_U32);
                let k = self.konst(ConstVal::TypeId(t));
                self.emit(Op::Const { dst, k }, ir.span(node));
                self.code.mark_typeid_tail(dst, t);
                Ok(TY_U32)
            }
            Kind::Cast { operand, from, to } => self.lower_cast(ir, node, *operand, from, to),
            Kind::ErrorExpr
            | Kind::Let { .. }
            | Kind::IfStmt { .. }
            | Kind::While { .. }
            | Kind::ForOf { .. }
            | Kind::ForC { .. }
            | Kind::Return { .. }
            | Kind::When { .. }
            | Kind::Break
            | Kind::Continue
            | Kind::ExprStmt { .. }
            | Kind::ErrorStmt => Err(()),
        }
    }

    fn build_into(self, shape: FuncShape) -> TcResult<FuncCode> {
        let disposal: std::collections::HashSet<TypeId> = {
            let mut set = std::collections::HashSet::new();
            for entry in self.build.decls() {
                let crate::keyed::DeclSpec::Struct { methods, .. } = &entry.kind else {
                    continue;
                };
                let has = methods.iter().any(|mk| {
                    self.build.decl(mk).is_some_and(|m| {
                        matches!(
                            &m.kind,
                            crate::keyed::DeclSpec::Method {
                                marker: Some(w), ..
                            } if w.id == rut_ir::sym::DISPOSAL_MARKER
                        )
                    })
                });
                if has {
                    set.insert(self.types.decl_ty(entry));
                }
            }
            set
        };
        let table = self.types.table();
        let positions = self.positions;
        Ok(self.code.finish(shape, &disposal, table, &positions))
    }
}

pub(crate) fn body(
    ctx: &mut PlaceCtx<'_, '_>,
    key: BodyKey,
    ir: &TypedIr,
    shape: FuncShape,
) -> TcResult<crate::keyed::LocalBody> {
    let saved_owner = ctx.owner.clone();
    let saved_module = ctx.owner_module;
    let saved_body = ctx.body.clone();
    if let BodyKey::Node { node, .. } = &key {
        ctx.owner = node.pkg.clone();
        ctx.owner_module = node.module;
    }
    ctx.body = Some(key.clone());
    let result = body_inner(ctx, key, ir, shape);
    ctx.owner = saved_owner;
    ctx.owner_module = saved_module;
    ctx.body = saved_body;
    result
}

fn body_inner(
    ctx: &mut PlaceCtx<'_, '_>,
    key: BodyKey,
    ir: &TypedIr,
    shape: FuncShape,
) -> TcResult<crate::keyed::LocalBody> {
    let node = match &key {
        BodyKey::Node { node, .. } => node.clone(),
        BodyKey::EngineNative(_) | BodyKey::HostFamily { .. } => {
            // host and engine-native bodies have no IR
            return Err(());
        }
    };
    // Reserve the body's slot at its ask, before its body lowers: local
    // body order is reservation order (roots before specializations).
    let _ = ctx.build.body_slot(key.clone());
    let sp = ir.span(ir.body);
    let at = sp.range(0, 0);
    let takes_self = match &key {
        BodyKey::Node { node, .. } => {
            if let Some(d) = ctx.decl(node) {
                matches!(
                    d.kind,
                    crate::keyed::DeclSpec::Method {
                        takes_self: true,
                        ..
                    }
                )
            } else {
                false
            }
        }
        _ => false,
    };
    let cell_law = frame::law(ir, takes_self);
    let mut frames = Frames::new();
    let root_mark = frames.push_root(key.clone(), cell_law);
    let owner = ctx.owner.clone();
    let owner_module = ctx.owner_module;
    let mut lower = Lowerer::new(
        ctx.scope,
        ctx.names,
        ctx.types,
        ctx.build,
        ctx.inputs,
        ctx.hosts,
        positions_of(ir),
        &mut frames,
        key.clone(),
        at,
        owner,
        owner_module,
    );
    let is_field_init = matches!(node.node.kind, rut_ast::NodeKindId::FieldDecl);
    if is_field_init {
        let _ = lower.lower_expr(ir, ir.body)?;
        let reg = lower.code.last_reg();
        lower.emit(Op::Ret { val: Some(reg) }, at);
        lower.verify_bindings(ir)?;
        let code = lower.build_into(shape)?;
        frames.pop(root_mark);
        Ok(ctx.build.define_body(key, code))
    } else {
        lower.setup_params(ir, at)?;
        let ret_ty = lower.ty(&ir.ret)?;
        let tail_ty = lower.lower_block_value(ir, ir.body)?;
        if let Some(t) = tail_ty {
            lower.emit_body_tail(ir, ir.body, t, ret_ty)?;
        }
        lower.emit(Op::Ret { val: None }, at);
        lower.verify_bindings(ir)?;
        let code = lower.build_into(shape)?;
        frames.pop(root_mark);
        Ok(ctx.build.define_body(key, code))
    }
}

impl<'a, 'b> Lowerer<'a, 'b> {
    fn verify_bindings(&mut self, ir: &TypedIr) -> TcResult<()> {
        for b in &ir.bindings {
            let Some(place) = self.frames.try_place(LocalRef {
                up: 0,
                binding: b.binding,
            }) else {
                continue;
            };
            let place = *place;
            let recorded = self.ty(&b.ty)?;
            if place.ty() != recorded {
                debug_assert!(
                    false,
                    "binding `{}` lowered with a different type",
                    b.name.text
                );
                return Err(());
            }
        }
        Ok(())
    }

    fn setup_params(&mut self, ir: &TypedIr, at: ModuleFileSpan) -> TcResult<()> {
        let mut entries = Vec::new();
        for pb in &ir.params {
            let ty = self.ty(&pb.ty)?;
            let reg = self.new_reg(ty);
            self.frames.bind(pb.binding, BindingPlace::Reg { reg, ty });
            entries.push((pb.binding, ty, reg));
        }
        for (b, ty, old) in entries {
            let name = binding_name(ir, b);
            if let Some(cty) = self.cell_for(b, name, ty) {
                let crec = self.new_reg(cty);
                let (argv_off, argc) = self.pool_args(&[old]);
                self.emit(
                    Op::MakeRecord {
                        dst: crec,
                        ty: cty,
                        argv_off,
                        argc,
                    },
                    at,
                );
                self.frames.bind(
                    b,
                    BindingPlace::Cell {
                        reg: crec,
                        cell: cty,
                        ty,
                    },
                );
            }
        }
        Ok(())
    }

    fn emit_body_tail(
        &mut self,
        ir: &TypedIr,
        body: IrNode,
        tail_ty: TypeId,
        ret_ty: TypeId,
    ) -> TcResult<()> {
        let _ = ret_ty;
        if tail_ty == TY_NIL {
            self.flow.set_terminated(true);
            return Ok(());
        }
        let sp_lo = match &ir.node(body).kind {
            Kind::Block { tail, tail_if, .. } => {
                if let Some(e) = tail {
                    ir.span(*e)
                } else if let Some(i) = tail_if {
                    ir.span(*i)
                } else {
                    ir.span(body)
                }
            }
            _ => ir.span(body),
        };
        let reg = self.code.last_reg();
        self.emit(Op::Ret { val: Some(reg) }, sp_lo);
        self.flow.set_terminated(true);
        Ok(())
    }
}

/// The transient type-ask context: borrows the package's inputs, scope
/// and host rows beside the caller's mutable type/build/name tables.
pub(crate) struct AskCtx<'a, 'g> {
    pub(crate) inputs: &'g CompileInputs<'a>,
    pub(crate) scope: &'g PkgScope<'a>,
    pub(crate) hosts: &'g mut crate::host::HostRows,
}

impl<'a, 'g> AskCtx<'a, 'g> {
    pub(crate) fn new(
        inputs: &'g CompileInputs<'a>,
        scope: &'g PkgScope<'a>,
        hosts: &'g mut crate::host::HostRows,
    ) -> AskCtx<'a, 'g> {
        AskCtx {
            inputs,
            scope,
            hosts,
        }
    }
}

impl TypeAsker for AskCtx<'_, '_> {
    fn ty_label(&self, scope: &PkgScope<'_>, types: &Types, ty: TypeId) -> String {
        crate::pkg::label::ty_name_of(scope, self.inputs, types, ty)
    }
    fn request_type(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        build: &mut Build<'_>,
        owner: &Spec,
        decl: IdentId,
        args: Vec<TypeId>,
    ) -> TcResult<TypeId> {
        let node = self
            .scope
            .foreign_generic_decl(decl)
            .or_else(|| {
                self.inputs.data(owner).and_then(|d| {
                    d.decls.iter().find_map(|e| {
                        (e.name.id == decl
                            && matches!(e.kind, DeclSpec::Struct { .. } | DeclSpec::Enum { .. }))
                        .then(|| e.key.clone())
                    })
                })
            })
            .ok_or(())?;
        let type_args: Vec<TypeKey> = args.iter().map(|&t| types.key_of(t)).collect();
        let key = TypeKey::Decl {
            decl: node,
            type_args,
        };
        let mut local_build = Build::over(self.scope.pkg());
        let mut ctx = PlaceCtx {
            inputs: self.inputs,
            scope: self.scope,
            types,
            names,
            pkg: self.scope.own_spec().clone(),
            owner: owner.clone(),
            owner_module: ModuleId::ROOT,
            body: None,
            hosts: self.hosts,
            build: &mut local_build,
        };
        let result = match Types::place(&mut ctx, &key, ModuleFileSpan::NONE) {
            Ok(t) => Ok(t),
            Err(e) => {
                let _ = e.record(&mut ctx, ModuleFileSpan::NONE);
                Err(())
            }
        };
        drop(ctx);
        build.append_diags(local_build.take_diags());
        result
    }
}

impl PlaceError {
    pub(crate) fn record(self, ctx: &mut PlaceCtx<'_, '_>, at: ModuleFileSpan) -> TcResult<()> {
        match self {
            PlaceError::NotPlaced => {
                ctx.err(at, "the type is not placed in this compile");
                Err(())
            }
            PlaceError::OpenKey(_) => {
                ctx.err(at, "an open generic key cannot be placed");
                Err(())
            }
            PlaceError::Diagnostic => Err(()),
        }
    }
}
