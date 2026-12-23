//! The function-compilation driver: `compile` dispatches an instantiation to the fused typecheck+emit walk (lambdas get their own entry) — the entry the monomorphization queue (pkg/mono.rs) drives.

use super::code::FuncShape;
use super::*;

/// which declaration an `Inst` compiles (v2's typed-handle dispatch —
/// the two body-bearing decl shapes share the compile driver). The
/// node is FILED: the dispatch enters its file, and the body reads
/// through its own file's tree.
enum FoundDecl {
    Fn(InFile<Handle<FnNode>>),
    Method(InFile<Handle<MethodDeclNode>>),
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Compile one instantiation into the slot `fid` of the Build.
    #[allow(clippy::result_unit_err)] // TcResult's unit marks "diag recorded"
    pub(crate) fn compile(
        scope: &PkgScope<'a>,
        names: &mut Interner,
        emit: &mut Emitter<'a>,
        types: &mut Types<'a>,
        build: &mut Build<'a>,
        inst: &Inst,
        fid: u32,
    ) -> TcResult<()> {
        // every body resolves in its DECL's module: the key's FILED
        // node names the file — the walk's one current file, held in
        // its Flow. Bare names and qualified heads from here on walk
        // that module's scope.
        let walk_mod = match &inst.key {
            FnKey::Lambda(n) => n.file,
            FnKey::AsyncBlock(n) => n.file,
            FnKey::HostThunk(_) => ModuleId::ROOT,
            FnKey::Free(name) => scope
                .fn_decl(name.id)
                .map(|node| node.file)
                .unwrap_or(ModuleId::ROOT),
            FnKey::Method { data, .. } => {
                // methods live in the type's file (the member-home law),
                // so the type decl's module is the body's
                scope
                    .datas_of()
                    .iter()
                    .find(|(n, _)| *n == data.id)
                    .map(|(_, d)| d.node.file)
                    .or_else(|| {
                        scope
                            .enums_of()
                            .iter()
                            .find(|(n, _)| *n == data.id)
                            .map(|(_, e)| e.node.file)
                    })
                    .unwrap_or(ModuleId::ROOT)
            }
        };
        // lambdas carry their capture list in the Build (`lambda_captures`)
        if let FnKey::Lambda(lambda_node) = inst.key {
            return Self::compile_lambda_fn(
                scope,
                names,
                emit,
                types,
                build,
                inst,
                fid,
                lambda_node,
            );
        }
        // an engine-backed thunk: a bodyless FuncCode whose
        // host names the embedder's registered body
        if let FnKey::HostThunk(ref thunk_name) = inst.key {
            return super::asyncfn::host::compile_host_thunk(build, fid, thunk_name.clone());
        }
        // an `async { }` block: the weave reads its mint plan (captures +
        // answer type) from types.mint_registry().async_block_sigs
        if let FnKey::AsyncBlock(node) = inst.key {
            return super::asyncfn::block::compile_async_block_fn(
                scope, names, emit, types, build, fid, node,
            );
        }
        // (fn decl handle | method decl handle, self_ty, struct_name) —
        // the FnNode/MethodDeclNode halves dispatch below
        let (found, self_ty, struct_name, fn_sp) = match &inst.key {
            FnKey::Free(name) => {
                let Some(fh) = scope.fn_decl(name.id) else {
                    return Ok(()); // unknown fn — already diagnosed
                };
                (FoundDecl::Fn(fh), None, None, fh.span(scope.files()))
            }
            FnKey::Method { data, name } => {
                let found =
                    if let Some((_, d)) = scope.datas_of().iter().find(|(n, _)| *n == data.id) {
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
                                types.instantiate(
                                    scope,
                                    build,
                                    names,
                                    emit,
                                    data.id,
                                    args,
                                    m.span(scope.files()),
                                )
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
                    mh.span(scope.files()),
                )
            }
            FnKey::Lambda(_) | FnKey::AsyncBlock(_) => unreachable!(),
            FnKey::HostThunk(_) => unreachable!(),
        };
        let is_async = match found {
            FoundDecl::Fn(fh) => fh.get(scope.files()).is_async(),
            FoundDecl::Method(mh) => mh.get(scope.files()).is_async(),
        };
        if is_async {
            // the landing: free async fns weave into the
            // engine-backed Future impls; async METHODS diagnose (the
            // loop's tasks are free fns in v1 — join lands later)
            if !matches!(inst.key, FnKey::Free(_)) {
                build.err(
                    fn_sp,
                    "async methods are not woven in this build — the loop's tasks are async free fns",
                );
                return Err(());
            }
            return super::asyncfn::weave::compile_async_fn(
                scope, names, emit, types, build, inst, fid,
            );
        }
        let (params, ret, generics, body, fn_name) = match found {
            // Fn bodies are always blocks — a bodiless signature (an
            // intrinsic row; a host row never queues — its thunk is
            // the unit lay's `HostThunk` inst) is not queued
            FoundDecl::Fn(fh) => {
                let f = fh.get(scope.files());
                let Some(b) = f.body else {
                    // a bodyless fn in the engine package is the
                    // intrinsic surface: keep the declared signature on
                    // the reserved FuncCode (the export row reads it);
                    // the lowering table intercepts every call through
                    // the export row's linkage flag
                    let param_nodes: Vec<_> = f
                        .params
                        .iter()
                        .filter_map(|p| scope.param_ty(walk_mod, *p))
                        .collect();
                    let params: Vec<TypeId> = param_nodes
                        .into_iter()
                        .map(|t| {
                            types.resolve_sig_ty_deep(
                                build,
                                scope,
                                names,
                                emit,
                                walk_mod,
                                t,
                                &inst.subst,
                                None,
                            )
                        })
                        .collect();
                    let ret = f
                        .ret
                        .map(|r| {
                            types.resolve_sig_ty_deep(
                                build,
                                scope,
                                names,
                                emit,
                                walk_mod,
                                r,
                                &inst.subst,
                                None,
                            )
                        })
                        .unwrap_or(TY_NIL);
                    // a body always ends in its terminator (the
                    // compiler's well-formedness law); every call is
                    // lowered before it can reach this stub
                    build.fill_stub(fid, params, ret);
                    return Ok(());
                };
                (f.params.clone(), f.ret, f.generics.clone(), b, f.name)
            }
            FoundDecl::Method(mh) => {
                let m = mh.get(scope.files());
                let Some(b) = m.body else {
                    // a bodyless method of the INTRINSIC surface
                    // (StackTrace::capture, …) is the engine's member
                    // row: keep the declared signature on the reserved
                    // FuncCode (the export row reads it). The
                    // stub-signature law: the declared signature
                    // resolves under THIS instantiation's substitution —
                    // the `#<param>` placeholder rows in the generic
                    // body check, the concrete rows at an emitted
                    // instantiation — the same env the body hands
                    // `resolve_sig_ty`; a generic struct's `T` is a
                    // parameter of the instantiation, never an unknown
                    // name. The lowering table intercepts every call
                    // through the export row's linkage flag. Any OTHER
                    // bodyless method is a mirror stub — link keys it by
                    // the EMPTY body and binds the call to the owner's
                    // compiled copy, so it must stay empty here.
                    if !self_ty.is_some_and(|t| types.type_is_intrinsic(scope, t)) {
                        return Ok(());
                    }
                    let mut params: Vec<TypeId> = Vec::new();
                    for &p in &m.params {
                        if scope.is_self_param(p) {
                            params.push(self_ty.unwrap_or(TY_ERR));
                        } else if let Some(t) = scope.param_ty(walk_mod, p) {
                            params.push(types.resolve(
                                build,
                                scope,
                                names,
                                emit,
                                walk_mod,
                                t,
                                &inst.subst,
                                self_ty,
                            ));
                        }
                    }
                    let ret = m
                        .ret
                        .map(|r| {
                            types.resolve(
                                build,
                                scope,
                                names,
                                emit,
                                walk_mod,
                                r,
                                &inst.subst,
                                self_ty,
                            )
                        })
                        .unwrap_or(TY_NIL);
                    // a body always ends in its terminator (the
                    // compiler's well-formedness law); every call is
                    // lowered before it can reach this stub
                    build.fill_stub(fid, params, ret);
                    return Ok(());
                };
                (m.params.clone(), m.ret, m.generics.clone(), b, m.name)
            }
        };
        // The body's bound-table input: the decl's own bounds, then —
        // for a method — the struct's `requires`. `TyEnv::new`'s ONE
        // walk arms both tables; the resolution order — bounds,
        // parameters, return — is diagnostic order, hence behavior,
        // so the frame arms BEFORE the parameters (BC4).
        let mut bounds: Vec<(rut_ir::Name, InFile<TyRef>)> = match found {
            FoundDecl::Fn(fh) => fh
                .get(scope.files())
                .bounds
                .iter()
                .map(|(g, t)| (scope.ir_name(walk_mod, *g), InFile::new(walk_mod, *t)))
                .collect(),
            FoundDecl::Method(mh) => mh
                .get(scope.files())
                .bounds
                .iter()
                .map(|(g, t)| (scope.ir_name(walk_mod, *g), InFile::new(walk_mod, *t)))
                .collect(),
        };
        // the struct's own bounds when this method is one of a generic
        // struct's (its methods or a trait impl over the struct)
        if let Some(cn) = struct_name {
            if let Some(d) = scope.find_data(cn) {
                bounds.extend(d.requires.clone());
            }
        }
        let env = TyEnv::new(
            scope,
            names,
            emit,
            types,
            build,
            TyEnvIn {
                subst: inst.subst.clone(),
                self_ty,
                current_struct: struct_name,
                bounds,
            },
        );
        let mut c = FnCompiler::new(
            scope,
            types,
            build,
            names,
            emit,
            env,
            Weave::new(false),
            fn_sp.range(0, 0),
            walk_mod,
        );
        // the capture law's pre-pass: names first (a fn-level walk over
        // the body), promotion at each `bind_local` once types resolve
        c.captures.pre_pass(
            c.pkg_scope,
            walk_mod,
            c.names,
            c.emit,
            c.types,
            c.build,
            c.env.subst(),
            ExprRef::Block(body),
        );
        // signature: params (self first for methods), resolved under subst.
        let mut param_tys: Vec<TypeId> = Vec::new();
        for p in &params {
            let ty = match *p {
                ParamRef::SelfParam(_) => self_ty.unwrap_or(TY_NIL),
                ParamRef::Param(ph) => match ph.get(c.ast()).ty {
                    Some(t) => c.resolve_type_now(t),
                    None => {
                        c.build.err(
                            c.at_any(p.any()),
                            format!(
                                "parameter `{}` needs a type annotation here",
                                c.spelling(ph.get(c.ast()).name)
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
        c.env.set_ret(ret_ty);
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
                    c.fn_scope.bind(
                        rut_ir::Name::new(sym::SELF, "self"),
                        reg,
                        param_tys[i],
                        false,
                        Vec::new(),
                    );
                }
                ParamRef::Param(ph) => {
                    let (name, ty_node) = {
                        let n = ph.get(c.ast());
                        (c.ir_name(n.name), n.ty)
                    };
                    let reg = c.new_reg(param_tys[i]);
                    // trait-typed parameters: the Inst carries this call's
                    // concrete origin (a trait parameter IS an implicit
                    // generic bound) — single origin ⇒ static
                    let origins =
                        if matches!(c.types.table().kind(param_tys[i]), TyKind::IfaceObj { .. }) {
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
                        c.env
                            .note_union_binding(c.pkg_scope, walk_mod, name.id, Some(tn));
                    }
                    c.fn_scope.bind(
                        name,
                        reg,
                        param_tys[i],
                        // params are mutable by default — no const params
                        false,
                        origins,
                    );
                }
                ParamRef::Error(_) => {}
            }
        }
        // the capture law: params promote too (a captured param
        // reassigned anywhere in the fn shares its slot).
        for li in 0..c.fn_scope.mark() {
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
        // Ret STILL emits — the IR stays well-formed ("must
        // end in Ret") — and the diagnostic aborts the run before
        // anything executes. `-> nil` fns keep the implicit return;
        // offer fns ride this same path and are covered.
        // fn bodies are always blocks (the body handle IS one)
        let body_is_block = true;
        if body_is_block && !c.flow.terminated() && ret_ty != TY_NIL && !c.types.is_err(ret_ty) {
            // the quiet-audit law: a poison return type already
            // diagnosed at its resolution — the missing-return verdict
            // against `<err>` would read as a false second error
            // the AST carries no ident span — anchor at the `-> T` the
            // message quotes (the fn node otherwise)
            let sp = match ret {
                Some(r) => c.at_any(r.any()),
                None => fn_sp,
            };
            c.build.err(
                sp,
                format!(
                    "missing return: `{}` is `-> {}` but a path reaches the end of the body",
                    c.spelling(fn_name),
                    c.types.name(ret_ty)
                ),
            );
        }
        // implicit `return` for nil fns; non-nil fns diagnosed above —
        // this fallback Ret is the dead tail the diagnostics reject
        c.emit(Op::Ret { val: None }, fn_sp.range(0, 0));
        let shape = FuncShape {
            name: c.spelling(fn_name).into(),
            params: param_tys,
            ret: ret_ty,
            n_captures: 0,
        };
        c.finish(fid, shape);
        Ok(())
    }

    /// Compile a lambda instantiation: declared params ++ captures.
    /// (`inst`'s substitution is not the body's env — the creation
    /// site's substitution, stored in `lambda_sigs`, re-arms it below.)
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn compile_lambda_fn(
        scope: &PkgScope<'a>,
        names: &mut Interner,
        emit: &mut Emitter<'a>,
        types: &mut Types<'a>,
        build: &mut Build<'a>,
        _inst: &Inst,
        fid: u32,
        lambda_node: InFile<Handle<LambdaNode>>,
    ) -> TcResult<()> {
        // the capture list was recorded when the MakeClosure was emitted;
        // the node we keyed on is the lambda BODY
        let (params, ret, body) = {
            let n = lambda_node.get(scope.files());
            (n.params.clone(), n.ret, n.body)
        };
        let caps = build.lambda_captures(fid);
        let lambda_sp = lambda_node.span(scope.files());
        // NOTE: lambda param/ret types were recorded... re-derive:
        // annotations resolve here; unannotated ones took the expected type
        // at the creation site —store those too. For M1 we re-resolve and
        // accept that an unannotated param's type must be reconstructible;
        // the creation site stored only captures. To stay correct, the
        // creation site also stores the resolved param/ret types:
        let saved = build.lambda_sig(fid);
        // the creation site's substitution re-arms this compiler's type
        // env: a lambda inside a generic fn/method resolves annotations
        // against the enclosing generics
        let lambda_subst = saved.as_ref().map(|s| s.2.clone()).unwrap_or_default();
        let env = TyEnv::new(
            scope,
            names,
            emit,
            types,
            build,
            TyEnvIn {
                subst: lambda_subst,
                self_ty: None,
                current_struct: None,
                bounds: Vec::new(),
            },
        );
        let mut c = FnCompiler::new(
            scope,
            types,
            build,
            names,
            emit,
            env,
            Weave::new(false),
            lambda_sp.range(0, 0),
            lambda_node.file,
        );
        // the creation site resolved every annotation under ITS
        // substitution — inside a generic fn/method a lambda body
        // re-resolves under an empty env (the lambda's Inst is
        // unit-local), so the stored types are the only ones that name
        // the enclosing generics. Prefer them; re-resolution is the
        // fallback (and agrees wherever the env is empty anyway).
        let mut param_tys = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let ty = match c.param_ty(*p) {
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
        c.env.set_ret(ret_ty);
        // the lambda body's own pre-pass: this frame promotes its own
        // bindings (nested closure sites under the body)
        c.captures.pre_pass(
            c.pkg_scope,
            lambda_node.file,
            c.names,
            c.emit,
            c.types,
            c.build,
            c.env.subst(),
            body,
        );
        // bind params then captures
        for (i, p) in params.iter().enumerate() {
            if let ParamRef::Param(ph) = *p {
                let name = c.ir_name(ph.get(c.ast()).name);
                let reg = c.new_reg(param_tys[i]);
                c.fn_scope.bind(
                    name,
                    reg,
                    param_tys[i],
                    // params are mutable by default — no const params
                    false,
                    Vec::new(),
                );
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
            match by_cell {
                Some(cty) => {
                    c.fn_scope
                        .bind_cell(n.clone(), reg, *t, *m, cap_origins.clone(), *cty)
                }
                None => c.fn_scope.bind(n.clone(), reg, *t, *m, cap_origins.clone()),
            }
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
            if !c.flow.terminated() && ret_ty != TY_NIL && !c.types.is_err(ret_ty) {
                c.build.err(
                    c.at(block),
                    format!(
                    "missing return: `lambda` is `-> {}` but a path reaches the end of the body",
                    c.types.name(ret_ty)
                ),
                );
            }
            c.emit(Op::Ret { val: None }, lambda_sp.range(0, 0));
        } else {
            let t = c.compile_expr(body, Some(ret_ty))?;
            // the quiet-audit law: a poison body or return type skips
            // the verdict; a placeholder side defers to the
            // instantiating compile
            if t != ret_ty
                && !c.types.is_err(t)
                && !c.types.is_err(ret_ty)
                && !c.placeholder_mentions(t)
                && !c.placeholder_mentions(ret_ty)
            {
                c.build.err(
                    c.at_any(body.any()),
                    format!(
                        "lambda returns `{}` but is typed `{}`",
                        c.types.name(t),
                        c.types.name(ret_ty)
                    ),
                );
            }
            c.emit(
                Op::Ret {
                    val: Some(c.code.last_reg()),
                },
                lambda_sp.range(0, 0),
            );
        }
        let shape = FuncShape {
            name: format!("lambda@{}", lambda_node.value.index()).into(),
            params: param_tys,
            ret: ret_ty,
            n_captures: n_caps,
        };
        c.finish(fid, shape);
        Ok(())
    }
}
