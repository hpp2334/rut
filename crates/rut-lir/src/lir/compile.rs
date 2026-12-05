//! The function-compilation driver: `compile` dispatches an instantiation to the fused typecheck+emit walk (lambda and `for..of` emit closures get their own entries) — the entry the monomorphization queue (check/inst.rs) drives.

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
    pub fn compile(ctx: &mut Ctx<'a>, inst: &Inst, fid: u32) -> TcResult<()> {
        // every body resolves in its DECL's module (phase 3): the key's
        // node names the file, the span names the module. Bare names
        // and qualified heads from here on walk that module's scope.
        match &inst.key {
            FnKey::Lambda(n) => ctx.cur_mod = ctx.mod_of(n.span(ctx.ast)).to_string(),
            FnKey::AsyncBlock(n) => ctx.cur_mod = ctx.mod_of(n.span(ctx.ast)).to_string(),
            FnKey::ForOfEmit { body, .. } => {
                ctx.cur_mod = ctx.mod_of(body.span(ctx.ast)).to_string()
            }
            FnKey::HostThunk(_) => {}
            FnKey::Free(name) => {
                if let Some((_, node)) = ctx.fn_nodes.iter().find(|(n, _)| *n == *name) {
                    ctx.cur_mod = ctx.mod_of(node.span(ctx.ast)).to_string();
                }
            }
            FnKey::Method { data, .. } => {
                // methods live in the type's file (the member-home law),
                // so the type decl's module is the body's
                let dn = ctx
                    .datas
                    .iter()
                    .find(|(n, _)| *n == *data)
                    .map(|(_, d)| d.node.span(ctx.ast))
                    .or_else(|| {
                        ctx.enums
                            .iter()
                            .find(|(n, _)| *n == *data)
                            .map(|(_, e)| e.node.span(ctx.ast))
                    });
                if let Some(dn) = dn {
                    ctx.cur_mod = ctx.mod_of(dn).to_string();
                }
            }
        }
        // lambdas carry their capture list in ctx.lambda_info
        if let FnKey::Lambda(lambda_node) = inst.key {
            return Self::compile_lambda_fn(ctx, inst, fid, lambda_node);
        }
        // a desugared `for..of` emit closure carries its signature in
        // ctx.for_of_sigs
        if let FnKey::ForOfEmit { body, var } = inst.key {
            return Self::compile_for_of_emit_fn(ctx, fid, body, var);
        }
        // an engine-backed thunk: a bodyless FuncCode whose
        // host_id names the embedder's registered body
        if let FnKey::HostThunk(thunk_name) = inst.key {
            return super::asyncfn::compile_host_thunk(ctx, fid, thunk_name);
        }
        // an `async { }` block: the weave reads its mint plan (captures +
        // answer type) from ctx.async_block_sigs
        if let FnKey::AsyncBlock(node) = inst.key {
            return super::asyncfn::compile_async_block_fn(ctx, fid, node);
        }
        // (fn decl handle | method decl handle, self_ty, is_method,
        // struct_name) — the FnNode/MethodDeclNode halves dispatch below
        let (found, self_ty, is_method, struct_name, fn_sp) = match &inst.key {
            // handled by the early return above
            FnKey::ForOfEmit { .. } => unreachable!(),
            FnKey::Free(name) => {
                let Some(fh) = ctx
                    .fn_nodes
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, n)| *n)
                else {
                    return Ok(()); // unknown fn —already diagnosed
                };
                (FoundDecl::Fn(fh), None, false, None, fh.span(ctx.ast))
            }
            FnKey::Method { data, name } => {
                let found = if let Some((_, d)) = ctx.datas.iter().find(|(n, _)| n == data) {
                    let d = d.clone();
                    let m = d.methods.iter().find(|(n, _)| n == name).map(|(_, n)| *n);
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
                                        .find(|(n, _)| n == g)
                                        .map(|(_, t)| *t)
                                        .unwrap_or(TY_I32)
                                })
                                .collect();
                            ctx.mk_data_inst(*data, args, m.span(ctx.ast))
                        };
                        (m, Some(self_ty), true, Some(*data))
                    })
                } else {
                    None
                };
                let Some((mh, self_ty, has_self, cname)) = found else {
                    return Ok(());
                };
                (
                    FoundDecl::Method(mh),
                    self_ty,
                    has_self,
                    cname,
                    mh.span(ctx.ast),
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
            // Fn bodies are always blocks — a bodiless signature (the
            // crossing rows, Decl mode) is not queued
            FoundDecl::Fn(fh) => {
                let f = fh.get(ctx.ast);
                let Some(b) = f.body else {
                    // a bodyless `pub fn` in core is the intrinsic
                    // surface: keep the declared signature on the
                    // reserved FuncCode (the surface row reads it); the
                    // lowering arms intercept every call by origin+name
                    let param_nodes: Vec<_> =
                        f.params.iter().filter_map(|p| ctx.param_ty(*p)).collect();
                    let params: Vec<TypeId> = param_nodes
                        .into_iter()
                        .map(|t| ctx.resolve_type(t, &[]))
                        .collect();
                    let ret = f.ret.map(|r| ctx.resolve_type(r, &[])).unwrap_or(TY_NIL);
                    let fc = &mut ctx.funcs[fid as usize];
                    fc.params = params;
                    fc.ret = ret;
                    // the verifier's well-formedness law wants a
                    // terminator; every call is lowered before it can
                    // reach this stub
                    fc.code = vec![Op::Ret { val: None }];
                    return Ok(());
                };
                (f.params.clone(), f.ret, f.generics.clone(), b, f.name.ident)
            }
            FoundDecl::Method(mh) => {
                let m = mh.get(ctx.ast);
                let Some(b) = m.body else {
                    return Ok(()); // bodiless shouldn't be queued
                };
                (m.params.clone(), m.ret, m.generics.clone(), b, m.name.ident)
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
            let bounds: Vec<(IdentId, TyRef)> = match found {
                FoundDecl::Fn(fh) => fh.get(ctx.ast).bounds.clone(),
                FoundDecl::Method(mh) => mh.get(ctx.ast).bounds.clone(),
            };
            for (g, b) in bounds {
                if ctx.bound_is_union(b) {
                    union_bounds.insert(g, b);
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
                        union_bounds.insert(g, b);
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
            let bounds: Vec<(IdentId, TyRef)> = match found {
                FoundDecl::Fn(fh) => fh.get(ctx.ast).bounds.clone(),
                FoundDecl::Method(mh) => mh.get(ctx.ast).bounds.clone(),
            };
            for (g, b) in &bounds {
                let members = ctx.resolve_bound_members(*b, &[]);
                for m in &members {
                    if let crate::check::BoundMember::Trait(tid) = m {
                        iface_bounds.entry(*g).or_default().push(*tid);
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
                            iface_bounds.entry(*g).or_default().push(*tid);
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
            span: 0,
            last_reg: 0,
            inline_self: None,
            inline_ret: None,
            inline_stack: Vec::new(),
            emit_closure: false,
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
                            p.span(c.ctx.ast),
                            format!(
                                "parameter `{}` needs a type annotation here",
                                c.ctx.name(ph.get(c.ctx.ast).name.ident)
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
                        name: sym::SELF,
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
                        (n.name.ident, n.ty)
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
                        c.note_union_binding(name, Some(tn));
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
            c.promote_param(li, 0);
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
        // entry fns ride this same path and are covered.
        // fn bodies are always blocks (the body handle IS one)
        let body_is_block = true;
        if body_is_block && !c.terminated && ret_ty != TY_NIL && !c.ctx.ty_is_err(ret_ty) {
            // the quiet-audit law: a poison return type already
            // diagnosed at its resolution — the missing-return verdict
            // against `<err>` would read as a false second error
            // the AST carries no ident span — anchor at the `-> T` the
            // message quotes (the fn node otherwise)
            let sp = match ret {
                Some(r) => r.span(c.ctx.ast),
                None => fn_sp,
            };
            c.ctx.err(
                sp,
                format!(
                    "missing return: `{}` is `-> {}` but a path reaches the end of the body",
                    c.ctx.name(fn_name),
                    c.ctx.type_name(ret_ty)
                ),
            );
        }
        // implicit `return` for nil fns; non-nil fns diagnosed above —
        // this fallback Ret is the dead tail the diagnostics reject
        c.emit(Op::Ret { val: None }, 0);
        c.resolve_labels();
        let (code, spans) = sroa::run(c.code, c.spans, &mut c.pools, &c.ctx.disposal_dense_set());
        let (code, spans, pools) = peephole::run(code, spans, c.pools, &c.ctx.types, &c.regs);
        let Pools { argv, labels, .. } = pools;
        let regs = c.regs;
        let fc = rut_core::binary::FuncCode {
            name: fn_name,
            params: param_tys,
            ret: ret_ty,
            is_method,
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
            host_id: None,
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
            span: 0,
            last_reg: 0,
            inline_self: None,
            inline_ret: None,
            inline_stack: Vec::new(),
            emit_closure: false,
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
                let name = ph.get(c.ctx.ast).name.ident;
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
                name: *n,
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
                    block.span(c.ctx.ast),
                    format!(
                    "missing return: `lambda` is `-> {}` but a path reaches the end of the body",
                    c.ctx.type_name(ret_ty)
                ),
                );
            }
            c.emit(Op::Ret { val: None }, 0);
        } else {
            let t = c.compile_expr(body, Some(ret_ty))?;
            // the quiet-audit law: a poison body or return type skips
            // the verdict
            if t != ret_ty && !c.ctx.ty_is_err(t) && !c.ctx.ty_is_err(ret_ty) {
                c.ctx.err(
                    body.span(c.ctx.ast),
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
                0,
            );
        }
        c.resolve_labels();
        let (code, spans) = sroa::run(c.code, c.spans, &mut c.pools, &c.ctx.disposal_dense_set());
        let (code, spans, pools) = peephole::run(code, spans, c.pools, &c.ctx.types, &c.regs);
        let Pools { argv, labels, .. } = pools;
        let regs = c.regs;
        let fc = rut_core::binary::FuncCode {
            name: c.ctx.intern(&format!("lambda@{}", lambda_node.index())),
            params: param_tys,
            ret: ret_ty,
            is_method: false,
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
            host_id: None,
        };
        let f = &mut c.ctx.funcs[fid as usize];
        *f = fc;
        Ok(())
    }

    /// Bind an emit closure's capture locals onto their parameter
    /// registers. The caller's parameter order is `[elem] + (cell) +
    /// caps`, so the captures must be pushed in exactly that order —
    /// after the element (and after a plain binder's shared cell), and
    /// BEFORE a destructured header's `GetF` temporaries.
    fn bind_emit_captures(&mut self, caps: &[Capture]) {
        for cap in caps {
            let Capture {
                name,
                ty,
                is_const,
                cell,
                origins,
            } = cap;
            let reg = self.new_reg(cell.unwrap_or(*ty));
            self.locals.push(Local {
                name: *name,
                reg,
                ty: *ty,
                is_const: *is_const,
                origins: origins.clone(),
                field: NO_FIELD,
                cell: *cell,
            });
        }
    }

    /// Compile a desugared `for..of` emit closure: one
    /// parameter `v: E`, return `bool` — the body runs, then `true`;
    /// `break`/`continue` were translated to returns at their sites.
    ///
    /// Under the sugar law the loop var is ONE variable reassigned per
    /// iteration: when the loop var itself is captured, the closure
    /// binds it cell-backed on the shared cell (the creation site
    /// pooled it) and stores the incoming element into the cell at
    /// frame entry — a stashed inner lambda sees the value current at
    /// call time, exactly like the fused `while`-shaped form.
    fn compile_for_of_emit_fn(
        ctx: &mut Ctx<'a>,
        fid: u32,
        body: Handle<BlockNode>,
        var: IdentId,
    ) -> TcResult<()> {
        let Some((elem_ty, caps, var_cell, is_const, destructure)) =
            ctx.for_of_sigs.get(&fid).cloned()
        else {
            return Ok(()); // creation site already diagnosed
        };
        let mut c = FnCompiler {
            ctx,
            regs: Vec::new(),
            code: Vec::new(),
            pools: Pools::new(),
            spans: Vec::new(),
            locals: Vec::new(),
            ret_ty: TY_BOOL,
            self_ty: None,
            subst: vec![],
            current_struct: None,
            depth: 0,
            loops: Vec::new(),
            labels: Vec::new(),
            fixups: Vec::new(),
            span: 0,
            last_reg: 0,
            inline_self: None,
            inline_ret: None,
            inline_stack: Vec::new(),
            emit_closure: true,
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
        // the emit closure's own pre-pass: its frame promotes its own
        // bindings (nested lambdas / for-of bodies under the loop body)
        c.capture_pre_pass(ExprRef::Block(body));
        // the incoming element: the desugar's per-iteration store source
        let preg = c.new_reg(elem_ty);
        // the capture ABI: the element is param 0, the captures are the
        // tail. A destructured header's field reads are body temporaries,
        // so they must land AFTER the capture locals; the plain binder
        // keeps its cell-first order.
        if destructure.is_some() {
            c.bind_emit_captures(&caps);
        }
        if let Some(names) = destructure.as_deref() {
            // the header's tuple pattern binds the element's fields (the
            // same `let` destructuring shape) — fresh names per frame
            let TyKind::Data { fields } = c.ctx.types.kind(elem_ty).clone() else {
                return Err(());
            };
            c.bind_tuple_fields(preg, &fields, names, is_const, 0);
        } else if let Some(cty) = var_cell {
            // the loop var, cell-backed on the SHARED cell (argv[1]);
            // frame entry stores the element into it. The header's
            // `const` rides the sig: the body's reassignments obey the
            // same law in this frame as in the outer one
            let crec = c.new_reg(cty);
            c.locals.push(Local {
                name: var,
                reg: crec,
                ty: elem_ty,
                is_const,
                origins: Vec::new(),
                field: NO_FIELD,
                cell: Some(cty),
            });
            let repr = c.ctx.types.repr_of(elem_ty);
            c.emit(
                Op::SetF {
                    obj: crec,
                    field: 0,
                    val: preg,
                    repr,
                },
                0,
            );
        } else {
            // the loop variable: the closure's parameter — a fresh binding
            // per iteration by construction (each emit call is a fresh frame);
            // loop-owned, so the capture law pools it when captured. The
            // header's `const` alone gates the body's reassignment of it
            c.locals.push(Local {
                name: var,
                reg: preg,
                ty: elem_ty,
                is_const,
                origins: Vec::new(),
                field: NO_FIELD,
                cell: None,
            });
        }
        if destructure.is_none() {
            c.bind_emit_captures(&caps);
        }
        if c.compile_block(body).is_err() {
            return Err(());
        }
        let t = c.new_reg(TY_BOOL);
        c.emit(Op::ConstRaw { dst: t, bits: 1 }, 0);
        c.emit(Op::Ret { val: Some(t) }, 0);
        c.resolve_labels();
        let (code, spans) = sroa::run(c.code, c.spans, &mut c.pools, &c.ctx.disposal_dense_set());
        let (code, spans, pools) = peephole::run(code, spans, c.pools, &c.ctx.types, &c.regs);
        let Pools { argv, labels, .. } = pools;
        let mut param_tys = vec![elem_ty];
        if let Some(cty) = var_cell {
            param_tys.push(cty);
        }
        for cap in &caps {
            param_tys.push(cap.cell.unwrap_or(cap.ty));
        }
        let regs = c.regs;
        let fc = rut_core::binary::FuncCode {
            name: c.ctx.intern(&format!("forof@{}", body.index())),
            params: param_tys,
            ret: TY_BOOL,
            is_method: false,
            n_captures: caps.len() as u32 + var_cell.iter().map(|_| 1usize).sum::<usize>() as u32,
            regs,
            argv,
            labels,
            code,
            spans,
            // pc → (line, col) is filled by the DRIVER, while the module
            // source is in hand — the compiler's span table stays
            // byte-offset-only
            pos: vec![],
            host_id: None,
        };
        let f = &mut c.ctx.funcs[fid as usize];
        *f = fc;
        Ok(())
    }
}
