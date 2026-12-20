//! The function-compilation driver: `compile` dispatches an instantiation to the fused typecheck+emit walk (lambdas get their own entry) — the entry the monomorphization queue (check/inst.rs) drives.

use super::*;

/// which declaration an `Inst` compiles (v2's typed-handle dispatch —
/// the two body-bearing decl shapes share the compile driver)
enum FoundDecl {
    Fn(Handle<FnNode>),
    Method(Handle<MethodDeclNode>),
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Compile one instantiation into `ctx.funcs[fid]`.
    #[allow(clippy::result_unit_err)] // TcResult's unit marks "diag recorded"
    pub(crate) fn compile(ctx: &mut Ctx<'a>, inst: &Inst, fid: u32) -> TcResult<()> {
        // every body resolves in its DECL's module (phase 3): the key's
        // node names the file, the span names the module. Bare names
        // and qualified heads from here on walk that module's scope.
        match &inst.key {
            FnKey::Lambda(n) => ctx.cur_mod = ctx.mod_of(n.module_file_span(ctx.ast)),
            FnKey::AsyncBlock(n) => ctx.cur_mod = ctx.mod_of(n.module_file_span(ctx.ast)),
            FnKey::HostThunk(_) => {}
            FnKey::Free(name) => {
                if let Some((_, node)) = ctx.fn_nodes.iter().find(|(n, _)| n.id == name.id) {
                    ctx.cur_mod = ctx.mod_of(node.module_file_span(ctx.ast));
                }
            }
            FnKey::Method { data, .. } => {
                // methods live in the type's file (the member-home law),
                // so the type decl's module is the body's
                let dn = ctx
                    .datas
                    .iter()
                    .find(|(n, _)| *n == data.id)
                    .map(|(_, d)| d.node.module_file_span(ctx.ast))
                    .or_else(|| {
                        ctx.enums
                            .iter()
                            .find(|(n, _)| *n == data.id)
                            .map(|(_, e)| e.node.module_file_span(ctx.ast))
                    });
                if let Some(dn) = dn {
                    ctx.cur_mod = ctx.mod_of(dn);
                }
            }
        }
        // lambdas carry their capture list in ctx.lambda_info
        if let FnKey::Lambda(lambda_node) = inst.key {
            return Self::compile_lambda_fn(ctx, inst, fid, lambda_node);
        }
        // an engine-backed thunk: a bodyless FuncCode whose
        // host names the embedder's registered body
        if let FnKey::HostThunk(ref thunk_name) = inst.key {
            return super::asyncfn::compile_host_thunk(ctx, fid, thunk_name.clone());
        }
        // an `async { }` block: the weave reads its mint plan (captures +
        // answer type) from ctx.mint.async_block_sigs
        if let FnKey::AsyncBlock(node) = inst.key {
            return super::asyncfn::compile_async_block_fn(ctx, fid, node);
        }
        // (fn decl handle | method decl handle, self_ty, struct_name) —
        // the FnNode/MethodDeclNode halves dispatch below
        let (found, self_ty, struct_name, fn_sp) = match &inst.key {
            FnKey::Free(name) => {
                let Some(fh) = ctx
                    .fn_nodes
                    .iter()
                    .find(|(n, _)| n.id == name.id)
                    .map(|(_, n)| *n)
                else {
                    return Ok(()); // unknown fn —already diagnosed
                };
                (FoundDecl::Fn(fh), None, None, fh.module_file_span(ctx.ast))
            }
            FnKey::Method { data, name } => {
                let found = if let Some((_, d)) = ctx.datas.iter().find(|(n, _)| *n == data.id) {
                    let d = d.clone();
                    let m = d
                        .methods
                        .iter()
                        .find(|(n, _)| n.id == name.id)
                        .map(|(_, n)| *n);
                    m.map(|m| {
                        // a generic struct's method is monomorphized per instantiation:
                        // `self_ty` is `Name<args>` from the Inst substitution, not the
                        // uninstantiated template
                        let self_ty = if d.generics.is_empty() {
                            d.ty
                        } else {
                            let args: Vec<TypeId> = d
                                .generics
                                .iter()
                                .map(|g| {
                                    inst.subst
                                        .iter()
                                        .find(|(n, _)| n.id == g.id)
                                        .map(|(_, t)| *t)
                                        .unwrap_or(TY_I32)
                                })
                                .collect();
                            ctx.mk_data_inst(data.id, args, m.module_file_span(ctx.ast))
                        };
                        (m, Some(self_ty), Some(data.id))
                    })
                } else {
                    None
                };
                let Some((mh, self_ty, cname)) = found else {
                    return Ok(());
                };
                (
                    FoundDecl::Method(mh),
                    self_ty,
                    cname,
                    mh.module_file_span(ctx.ast),
                )
            }
            FnKey::Lambda(_) | FnKey::AsyncBlock(_) => unreachable!(),
            FnKey::HostThunk(_) => unreachable!(),
        };
        let is_async = match found {
            FoundDecl::Fn(fh) => fh.get(ctx.ast).is_async(),
            FoundDecl::Method(mh) => mh.get(ctx.ast).is_async(),
        };
        if is_async {
            // the landing: free async fns weave into the
            // engine-backed Future impls; async METHODS diagnose (the
            // loop's tasks are free fns in v1 — join lands later)
            if !matches!(inst.key, FnKey::Free(_)) {
                ctx.err(
                    fn_sp,
                    "async methods are not woven in this build — the loop's tasks are async free fns",
                );
                return Err(());
            }
            return super::asyncfn::compile_async_fn(ctx, inst, fid);
        }
        let (params, ret, generics, body, fn_name) = match found {
            // Fn bodies are always blocks — a bodiless signature (an
            // intrinsic row; a host row never queues — its thunk is
            // the unit lay's `HostThunk` inst) is not queued
            FoundDecl::Fn(fh) => {
                let f = fh.get(ctx.ast);
                let Some(b) = f.body else {
                    // a bodyless fn in the engine package is the
                    // intrinsic surface: keep the declared signature on
                    // the reserved FuncCode (the export row reads it);
                    // the lowering table intercepts every call through
                    // the export row's linkage flag
                    let param_nodes: Vec<_> =
                        f.params.iter().filter_map(|p| ctx.param_ty(*p)).collect();
                    let params: Vec<TypeId> = param_nodes
                        .into_iter()
                        .map(|t| ctx.resolve_type(t, &inst.subst))
                        .collect();
                    let ret = f
                        .ret
                        .map(|r| ctx.resolve_type(r, &inst.subst))
                        .unwrap_or(TY_NIL);
                    let fc = &mut ctx.funcs[fid as usize];
                    fc.params = params;
                    fc.ret = ret;
                    // the verifier's well-formedness law wants a
                    // terminator; every call is lowered before it can
                    // reach this stub
                    fc.code = vec![Op::Ret { val: None }];
                    return Ok(());
                };
                (f.params.clone(), f.ret, f.generics.clone(), b, f.name)
            }
            FoundDecl::Method(mh) => {
                let m = mh.get(ctx.ast);
                let Some(b) = m.body else {
                    // a bodyless method of the INTRINSIC surface
                    // (StackTrace::capture, …) is the engine's member
                    // row: keep the declared signature on the reserved
                    // FuncCode (the export row reads it). The
                    // stub-signature law: the declared signature
                    // resolves under THIS instantiation's substitution —
                    // the `#<param>` placeholder rows in the template
                    // window, the concrete rows at a seeded
                    // instantiation — the same env the body hands
                    // `resolve_sig_ty`; a generic struct's `T` is a
                    // parameter of the instantiation, never an unknown
                    // name. The lowering table intercepts every call
                    // through the export row's linkage flag. Any OTHER
                    // bodyless method is a mirror stub — link keys it by
                    // the EMPTY body and binds the call to the owner's
                    // compiled copy, so it must stay empty here.
                    if !self_ty.is_some_and(|t| ctx.type_is_intrinsic(t)) {
                        return Ok(());
                    }
                    let mut params: Vec<TypeId> = Vec::new();
                    for &p in &m.params {
                        if ctx.is_self_param(p) {
                            params.push(self_ty.unwrap_or(TY_ERR));
                        } else if let Some(t) = ctx.param_ty(p) {
                            params.push(ctx.resolve_sig_ty(t, &inst.subst, self_ty));
                        }
                    }
                    let ret = m
                        .ret
                        .map(|r| ctx.resolve_sig_ty(r, &inst.subst, self_ty))
                        .unwrap_or(TY_NIL);
                    let fc = &mut ctx.funcs[fid as usize];
                    fc.params = params;
                    fc.ret = ret;
                    // the verifier's well-formedness law wants a
                    // terminator; every call is lowered before it can
                    // reach this stub
                    fc.code = vec![Op::Ret { val: None }];
                    return Ok(());
                };
                (m.params.clone(), m.ret, m.generics.clone(), b, m.name)
            }
        };
        // Type-union bounds in scope for THIS instantiation (native-fastpath
        // phase 1): the item's own bounds plus — for a
        // struct method — the struct's `requires`. Only union-SPELLED
        // bounds register: a trait bound stays admission-only, and its
        // method calls keep resolving per instantiation (the
        // single-trait `K requires Trait` law).
        let mut union_bounds: std::collections::HashMap<IdentId, TyRef> =
            std::collections::HashMap::new();
        {
            let bounds: Vec<(rut_ir::Name, TyRef)> = match found {
                FoundDecl::Fn(fh) => fh
                    .get(ctx.ast)
                    .bounds
                    .iter()
                    .map(|(g, t)| (ctx.ir_name(*g), *t))
                    .collect(),
                FoundDecl::Method(mh) => mh
                    .get(ctx.ast)
                    .bounds
                    .iter()
                    .map(|(g, t)| (ctx.ir_name(*g), *t))
                    .collect(),
            };
            for (g, b) in bounds {
                if ctx.bound_is_union(b) {
                    union_bounds.insert(g.id, b);
                }
            }
        }
        // the struct's own bounds when this method is one of a generic
        // struct's (its methods or a trait impl over the struct)
        if let Some(cn) = struct_name {
            let crequires = ctx.find_data(cn).map(|d| d.requires.clone());
            if let Some(rs) = crequires {
                for (g, b) in rs {
                    if ctx.bound_is_union(b) {
                        union_bounds.insert(g.id, b);
                    }
                }
            }
        }
        // interface bounds in scope (the mirror-body law's lookup): a
        // NON-union bound naming an interface arms param ident →
        // interface id, so a member call on a carried instantiation
        // binds through the bound's descriptor
        let mut iface_bounds: std::collections::HashMap<IdentId, Vec<u32>> =
            std::collections::HashMap::new();
        {
            let bounds: Vec<(rut_ir::Name, TyRef)> = match found {
                FoundDecl::Fn(fh) => fh
                    .get(ctx.ast)
                    .bounds
                    .iter()
                    .map(|(g, t)| (ctx.ir_name(*g), *t))
                    .collect(),
                FoundDecl::Method(mh) => mh
                    .get(ctx.ast)
                    .bounds
                    .iter()
                    .map(|(g, t)| (ctx.ir_name(*g), *t))
                    .collect(),
            };
            for (g, b) in &bounds {
                let members = ctx.resolve_bound_members(*b, &[]);
                for m in &members {
                    if let crate::check::BoundMember::Trait(tid) = m {
                        iface_bounds.entry(g.id).or_default().push(*tid);
                    }
                }
            }
            if let Some(cn) = struct_name {
                let rs = ctx
                    .find_data(cn)
                    .map(|d| d.requires.clone())
                    .unwrap_or_default();
                for (g, b) in &rs {
                    let members = ctx.resolve_bound_members(*b, &[]);
                    for m in &members {
                        if let crate::check::BoundMember::Trait(tid) = m {
                            iface_bounds.entry(g.id).or_default().push(*tid);
                        }
                    }
                }
            }
        }
        let mut c = FnCompiler {
            ctx,
            regs: Vec::new(),
            code: Vec::new(),
            pools: Pools::new(),
            spans: Vec::new(),
            locals: Vec::new(),
            ret_ty: TY_NIL,
            self_ty,
            subst: inst.subst.clone(),
            current_struct: struct_name,
            depth: 0,
            loops: Vec::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
            span: fn_sp.range(0, 0),
            last_reg: 0,
            inline_self: None,
            inline_ret: None,
            inline_stack: Vec::new(),
            union_bounds,
            iface_bounds,
            union_syms: std::collections::HashMap::new(),
            async_frame: None,
            assigned: std::collections::HashSet::new(),
            captured: std::collections::HashSet::new(),
            cell_counter: 0,
            async_infer: false,
            async_founds: Vec::new(),
            terminated: false,
            typeid_tail: None,
            cond_fold_tail: None,
        };
        // the capture law's pre-pass: names first (a fn-level walk over
        // the body), promotion at each `bind_local` once types resolve
        c.capture_pre_pass(ExprRef::Block(body));
        // signature: params (self first for methods), resolved under subst.
        let mut param_tys: Vec<TypeId> = Vec::new();
        for p in &params {
            let ty = match *p {
                ParamRef::SelfParam(_) => self_ty.unwrap_or(TY_NIL),
                ParamRef::Param(ph) => match ph.get(c.ctx.ast).ty {
                    Some(t) => c.resolve_type_now(t),
                    None => {
                        c.ctx.err(
                            p.module_file_span(c.ctx.ast),
                            format!(
                                "parameter `{}` needs a type annotation here",
                                c.ctx.spelling(ph.get(c.ctx.ast).name)
                            ),
                        );
                        TY_I32
                    }
                },
                ParamRef::Error(_) => TY_I32,
            };
            param_tys.push(ty);
        }
        // ret
        let ret_ty = ret.map(|r| c.resolve_type_now(r)).unwrap_or(TY_NIL);
        c.ret_ty = ret_ty;
        // this instantiation's concrete origins for the fn's trait-typed
        // parameters, in declaration order
        let mut param_origins = inst.iface_origins.clone();
        let mut param_origins_iter = param_origins.drain(..);
        // bind params as locals — argv maps positionally onto the callee's
        // registers, so the parameter registers stay contiguous here
        for (i, p) in params.iter().enumerate() {
            match *p {
                ParamRef::SelfParam(_) => {
                    let reg = c.new_reg(param_tys[i]);
                    // bind `self` (well-known symbol): the local is only ever
                    // FOUND where the body spells `self`, so binding it
                    // unconditionally is safe
                    c.locals.push(Local {
                        name: rut_ir::Name::new(sym::SELF, "self"),
                        reg,
                        ty: param_tys[i],
                        is_const: false,
                        origins: Vec::new(),
                        field: NO_FIELD,
                        cell: None,
                    });
                }
                ParamRef::Param(ph) => {
                    let (name, ty_node) = {
                        let n = ph.get(c.ctx.ast);
                        (c.ctx.ir_name(n.name), n.ty)
                    };
                    let reg = c.new_reg(param_tys[i]);
                    // trait-typed parameters: the Inst carries this call's
                    // concrete origin (a trait parameter IS an implicit
                    // generic bound) — single origin ⇒ static
                    let origins =
                        if matches!(c.ctx.types.kind(param_tys[i]), TyKind::IfaceObj { .. }) {
                            param_origins_iter
                                .next()
                                .map(|t| vec![t])
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                    // union-bound provenance: a param whose
                    // declared type NODE spells a union-bounded generic
                    // records that generic — method calls on it gate on
                    // every member of the bound
                    if let Some(tn) = ty_node {
                        c.note_union_binding(name.id, Some(tn));
                    }
                    c.locals.push(Local {
                        name,
                        reg,
                        ty: param_tys[i],
                        // params are mutable by default — no const params
                        is_const: false,
                        origins,
                        field: NO_FIELD,
                        cell: None,
                    });
                }
                ParamRef::Error(_) => {}
            }
        }
        // the capture law: params promote too (a captured param
        // reassigned anywhere in the fn shares its slot).
        for li in 0..c.locals.len() {
            c.promote_param(li, fn_sp.range(0, 0));
        }
        let _ = generics; // user generic methods unsupported (diag at call)
                          // body: the block's TAIL (an explicit tail expression, or a
                          // tail-position `if` statement with an else) is the implicit
                          // return — Rust-style. The tail value is checked against the
                          // fn's return type and counted as the return for the
                          // definite-return law below.
        let tail_ty = c.compile_block_value(body, Some(ret_ty))?;
        if let Some(t) = tail_ty {
            c.emit_body_tail(body, t, ret_ty);
        }
        // Definite-return analysis (the "checked loosely" comment, now
        // real): a non-nil fn must return on every path — the silent
        // fall-through used to land in the fallback Ret below and the
        // caller read a never-written ABI answer register (debug:
        // "null reference produced", release: SIGSEGV). The fallback
        // Ret STILL emits — the IR stays verifier-well-formed ("must
        // end in Ret") — and the diagnostic aborts the run before
        // anything executes. `-> nil` fns keep the implicit return;
        // offer fns ride this same path and are covered.
        // fn bodies are always blocks (the body handle IS one)
        let body_is_block = true;
        if body_is_block && !c.terminated && ret_ty != TY_NIL && !c.ctx.ty_is_err(ret_ty) {
            // the quiet-audit law: a poison return type already
            // diagnosed at its resolution — the missing-return verdict
            // against `<err>` would read as a false second error
            // the AST carries no ident span — anchor at the `-> T` the
            // message quotes (the fn node otherwise)
            let sp = match ret {
                Some(r) => r.module_file_span(c.ctx.ast),
                None => fn_sp,
            };
            c.ctx.err(
                sp,
                format!(
                    "missing return: `{}` is `-> {}` but a path reaches the end of the body",
                    c.ctx.spelling(fn_name),
                    c.ctx.type_name(ret_ty)
                ),
            );
        }
        // implicit `return` for nil fns; non-nil fns diagnosed above —
        // this fallback Ret is the dead tail the diagnostics reject
        c.emit(Op::Ret { val: None }, fn_sp.range(0, 0));
        c.resolve_labels();
        let (code, spans) = sroa::run(c.code, c.spans, &mut c.pools, &c.ctx.disposal_set());
        let (code, spans, pools) = peephole::run(code, spans, c.pools, &c.ctx.types, &c.regs);
        let Pools { argv, labels, .. } = pools;
        let regs = c.regs;
        let fc = rut_ir::program::FuncCode {
            name: c.ctx.spelling(fn_name).into(),
            params: param_tys,
            ret: ret_ty,
            n_captures: 0,
            regs,
            argv,
            labels,
            code,
            spans,
            // pc → (line, col) is filled by the DRIVER, while the module
            // source is in hand — the compiler's span table stays
            // byte-offset-only
            pos: vec![],
            host: None,
        };
        let f = &mut c.ctx.funcs[fid as usize];
        *f = fc;
        Ok(())
    }

    /// Compile a lambda instantiation: declared params ++ captures.
    pub(crate) fn compile_lambda_fn(
        ctx: &mut Ctx<'a>,
        inst: &Inst,
        fid: u32,
        lambda_node: Handle<LambdaNode>,
    ) -> TcResult<()> {
        // the capture list was recorded when the MakeClosure was emitted;
        // the node we keyed on is the lambda BODY
        let (params, ret, body) = {
            let n = lambda_node.get(ctx.ast);
            (n.params.clone(), n.ret, n.body)
        };
        let caps = ctx.lambda_info.get(&fid).cloned().unwrap_or_default();
        let lambda_sp = lambda_node.module_file_span(ctx.ast);
        let mut c = FnCompiler {
            ctx,
            regs: Vec::new(),
            code: Vec::new(),
            pools: Pools::new(),
            spans: Vec::new(),
            locals: Vec::new(),
            ret_ty: TY_NIL,
            self_ty: None,
            subst: inst.subst.clone(),
            current_struct: None,
            depth: 0,
            loops: Vec::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
            span: lambda_sp.range(0, 0),
            last_reg: 0,
            inline_self: None,
            inline_ret: None,
            inline_stack: Vec::new(),
            union_bounds: std::collections::HashMap::new(),
            iface_bounds: std::collections::HashMap::new(),
            union_syms: std::collections::HashMap::new(),
            async_frame: None,
            assigned: std::collections::HashSet::new(),
            captured: std::collections::HashSet::new(),
            cell_counter: 0,
            async_infer: false,
            async_founds: Vec::new(),
            terminated: false,
            typeid_tail: None,
            cond_fold_tail: None,
        };
        // NOTE: lambda param/ret types were recorded... re-derive:
        // annotations resolve here; unannotated ones took the expected type
        // at the creation site —store those too. For M1 we re-resolve and
        // accept that an unannotated param's type must be reconstructible;
        // the creation site stored only captures. To stay correct, the
        // creation site also stores the resolved param/ret types:
        let saved = c.ctx.lambda_sigs.get(&fid).cloned();
        // the creation site's substitution re-arms this compiler's type
        // env: a lambda inside a generic fn/method resolves annotations
        // against the enclosing generics
        c.subst = saved.as_ref().map(|s| s.2.clone()).unwrap_or_default();
        // the creation site resolved every annotation under ITS
        // substitution — inside a generic fn/method a lambda body
        // re-resolves under an empty env (the lambda's Inst is
        // unit-local), so the stored types are the only ones that name
        // the enclosing generics. Prefer them; re-resolution is the
        // fallback (and agrees wherever the env is empty anyway).
        let mut param_tys = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let ty = match c.ctx.param_ty(*p) {
                Some(t) => saved
                    .as_ref()
                    .and_then(|s| s.0.get(i).copied())
                    .unwrap_or_else(|| c.resolve_type_now(t)),
                None => saved
                    .as_ref()
                    .and_then(|s| s.0.get(i).copied())
                    .unwrap_or(TY_I32),
            };
            param_tys.push(ty);
        }
        let ret_ty = saved
            .as_ref()
            .map(|s| s.1)
            .or_else(|| ret.map(|r| c.resolve_type_now(r)))
            .unwrap_or(TY_NIL);
        c.ret_ty = ret_ty;
        // the lambda body's own pre-pass: this frame promotes its own
        // bindings (nested closure sites under the body)
        c.capture_pre_pass(body);
        // bind params then captures
        for (i, p) in params.iter().enumerate() {
            if let ParamRef::Param(ph) = *p {
                let name = c.ctx.ir_name(ph.get(c.ctx.ast).name);
                let reg = c.new_reg(param_tys[i]);
                c.locals.push(Local {
                    name,
                    reg,
                    ty: param_tys[i],
                    // params are mutable by default — no const params
                    is_const: false,
                    origins: Vec::new(),
                    field: NO_FIELD,
                    cell: None,
                });
            }
        }
        for cap in &caps {
            let Capture {
                name: n,
                ty: t,
                is_const: m,
                cell: by_cell,
                origins: cap_origins,
            } = cap;
            // a promoted capture's parameter carries the SHARED cell's
            // handle — the local re-binds cell-backed so both frames
            // route through one slot (stay-linked for the binding's scope)
            let reg = c.new_reg(by_cell.unwrap_or(*t));
            c.locals.push(Local {
                name: n.clone(),
                reg,
                ty: *t,
                is_const: *m,
                origins: cap_origins.clone(),
                field: NO_FIELD,
                cell: *by_cell,
            });
            // captures are part of the fn's parameter list (after declared)
            param_tys.push(by_cell.unwrap_or(*t));
        }
        let n_caps = caps.len() as u32;
        // body: block or single expression (arrows)
        if let Some(block) = body.as_block() {
            // the block's TAIL is the lambda's answer (Rust-style
            // implicit return — the same law as a fn body)
            let tail_ty = c.compile_block_value(block, Some(ret_ty))?;
            if let Some(t) = tail_ty {
                c.emit_body_tail(block, t, ret_ty);
            }
            // the same definite-return law as compile_fn: the lambda's
            // BLOCK form falls through exactly like a fn body when no
            // tail answers (the arrow-expression form returns its
            // expression — checked below); the fallback Ret still emits
            // for IR well-formedness. The quiet-audit law: a poison
            // return type already diagnosed at its resolution.
            if !c.terminated && ret_ty != TY_NIL && !c.ctx.ty_is_err(ret_ty) {
                c.ctx.err(
                    block.module_file_span(c.ctx.ast),
                    format!(
                    "missing return: `lambda` is `-> {}` but a path reaches the end of the body",
                    c.ctx.type_name(ret_ty)
                ),
                );
            }
            c.emit(Op::Ret { val: None }, lambda_sp.range(0, 0));
        } else {
            let t = c.compile_expr(body, Some(ret_ty))?;
            // the quiet-audit law: a poison body or return type skips
            // the verdict
            if t != ret_ty && !c.ctx.ty_is_err(t) && !c.ctx.ty_is_err(ret_ty) {
                c.ctx.err(
                    body.module_file_span(c.ctx.ast),
                    format!(
                        "lambda returns `{}` but is typed `{}`",
                        c.ctx.type_name(t),
                        c.ctx.type_name(ret_ty)
                    ),
                );
            }
            c.emit(
                Op::Ret {
                    val: Some(c.last_reg),
                },
                lambda_sp.range(0, 0),
            );
        }
        c.resolve_labels();
        let (code, spans) = sroa::run(c.code, c.spans, &mut c.pools, &c.ctx.disposal_set());
        let (code, spans, pools) = peephole::run(code, spans, c.pools, &c.ctx.types, &c.regs);
        let Pools { argv, labels, .. } = pools;
        let regs = c.regs;
        let fc = rut_ir::program::FuncCode {
            name: format!("lambda@{}", lambda_node.index()).into(),
            params: param_tys,
            ret: ret_ty,
            n_captures: n_caps,
            regs,
            argv,
            labels,
            code,
            spans,
            // pc → (line, col) is filled by the DRIVER, while the module
            // source is in hand — the compiler's span table stays
            // byte-offset-only
            pos: vec![],
            host: None,
        };
        let f = &mut c.ctx.funcs[fid as usize];
        *f = fc;
        Ok(())
    }
}
