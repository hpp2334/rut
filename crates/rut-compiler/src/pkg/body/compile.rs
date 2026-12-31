//! The function-compilation driver: `compile` typechecks an instantiation
//! and records its typed IR — the entry the monomorphization queue
//! (pkg/mono.rs) drives; lowering places the code.

use super::*;
use crate::typed::TypedIr;

/// which declaration an `BodySpec` compiles (v2's typed-handle dispatch —
/// the two body-bearing decl shapes share the compile driver). The
/// node is FILED: the dispatch enters its file, and the body reads
/// through its own file's tree.
enum FoundDecl {
    Fn(InFile<Handle<FnNode>>),
    Method(InFile<Handle<MethodDeclNode>>),
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Typecheck one instantiation, recording its typed IR. The sink's
    /// bodyless rows (a host thunk, a bodyless stub) are placed here;
    /// every body answers its IR for the lowering pass.
    pub(crate) fn compile(compile: &mut Compile<'_>, inst: &BodySpec) -> TcResult<Option<TypedIr>> {
        let walk_mod = match &inst.key {
            BodyNode::Free(at) => at.at.file,
            BodyNode::Method(at) => at.at.file,
        };
        let (found, self_ty, struct_name, fn_sp) = match &inst.key {
            BodyNode::Free(fh) => (
                FoundDecl::Fn(fh.at),
                None,
                None,
                fh.at.span(compile.scope.files()),
            ),
            BodyNode::Method(mh) => {
                let Some(d) = compile.build.data_of_method(&compile.scope, mh.at).cloned() else {
                    return Ok(None);
                };
                let generics = match &d.kind {
                    crate::keyed::DeclSpec::Struct { generics, .. } => generics.clone(),
                    _ => Vec::new(),
                };
                let self_ty = if generics.is_empty() {
                    compile.types.decl_ty(&d)
                } else {
                    let args: Vec<TypeId> = (0..generics.len())
                        .map(|i| inst.subst.get(i).map(|(_, t)| *t).unwrap_or(TY_I32))
                        .collect();
                    compile.instantiate(d.name.id, args, mh.at.span(compile.scope.files()))
                };
                (
                    FoundDecl::Method(mh.at),
                    Some(self_ty),
                    Some(d.name.id),
                    mh.at.span(compile.scope.files()),
                )
            }
        };
        let (params, ret, body, fn_name) = match found {
            FoundDecl::Fn(fh) => {
                let f = fh.get(compile.scope.files());
                let Some(b) = f.body else {
                    return Ok(None);
                };
                (f.params.clone(), f.ret, b, f.name)
            }
            FoundDecl::Method(mh) => {
                let m = mh.get(compile.scope.files());
                let Some(b) = m.body else {
                    return Ok(None);
                };
                (m.params.clone(), m.ret, b, m.name)
            }
        };
        let mut bounds: Vec<(crate::vocab::Name, InFile<TyRef>)> = match found {
            FoundDecl::Fn(fh) => fh
                .get(compile.scope.files())
                .bounds
                .iter()
                .map(|(g, t)| {
                    (
                        compile.scope.ir_name(walk_mod, *g),
                        InFile::new(walk_mod, *t),
                    )
                })
                .collect(),
            FoundDecl::Method(mh) => mh
                .get(compile.scope.files())
                .bounds
                .iter()
                .map(|(g, t)| {
                    (
                        compile.scope.ir_name(walk_mod, *g),
                        InFile::new(walk_mod, *t),
                    )
                })
                .collect(),
        };
        if let Some(cn) = struct_name {
            if let Some(entry) = compile.build.find_data(&compile.scope, cn) {
                let any = rut_ast::AnyHandle {
                    kind: entry.key.node.kind,
                    idx: entry.key.node.idx,
                };
                if let Some(h) = any.downcast::<rut_ast::StructNode>() {
                    let m = entry.key.module;
                    bounds.extend(
                        h.get(compile.scope.ast(m))
                            .requires
                            .iter()
                            .map(|(g, t)| (compile.scope.ir_name(m, *g), InFile::new(m, *t))),
                    );
                }
            }
        }
        let is_async = match found {
            FoundDecl::Fn(fh) => fh.get(compile.scope.files()).is_async(),
            FoundDecl::Method(mh) => mh.get(compile.scope.files()).is_async(),
        };
        let env = TyEnv::new(
            compile,
            TyEnvIn {
                subst: inst.subst.clone(),
                self_ty,
                current_struct: struct_name,
                bounds,
            },
        );
        let mut c = FnCompiler::new(compile, env, fn_sp.range(0, 0), walk_mod);
        let mut param_tys: Vec<TypeId> = Vec::new();
        for p in &params {
            let ty = match *p {
                ParamRef::SelfParam(_) => self_ty.unwrap_or(TY_NIL),
                ParamRef::Param(ph) => match ph.get(c.ast()).ty {
                    Some(t) => c.resolve_type_now(t),
                    None => {
                        c.compile.build.err(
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
        let ret_ty = ret.map(|r| c.resolve_type_now(r)).unwrap_or(TY_NIL);
        let fut_ty = c.future_ret(is_async, ret_ty);
        c.env.set_ret(fut_ty);
        for (i, p) in params.iter().enumerate() {
            match *p {
                ParamRef::SelfParam(_) => {
                    let b = c.bind_local(
                        crate::vocab::Name::new(sym::SELF, "self"),
                        param_tys[i],
                        false,
                        Vec::new(),
                    );
                    c.recorder
                        .note_param(b, c.compile.types.key_of(param_tys[i]));
                }
                ParamRef::Param(ph) => {
                    let (name, ty_node) = {
                        let n = ph.get(c.ast());
                        (c.ir_name(n.name), n.ty)
                    };
                    if let Some(tn) = ty_node {
                        c.env
                            .note_union_binding(&c.compile.scope, walk_mod, name.id, Some(tn));
                    }
                    let b = c.bind_local(name, param_tys[i], false, Vec::new());
                    c.recorder
                        .note_param(b, c.compile.types.key_of(param_tys[i]));
                }
                ParamRef::Error(_) => {}
            }
        }
        if is_async {
            let body_sp = c.at(body);
            let ret_at = match ret {
                Some(r) => c.at_any(r.any()),
                None => fn_sp,
            };
            let body_node = c.compile.scope.node_key(walk_mod, body.any());
            let bm = c.recorder.mark();
            let am = c.recorder.mark();
            super::asyncfn::block::compile_async_body(
                &mut c,
                InFile::new(walk_mod, body),
                body_node,
                Some(ret_ty),
                super::asyncfn::block::AsyncHome::Decl {
                    name: fn_name,
                    ret_at,
                },
                body_sp,
            )?;
            let child = c
                .recorder
                .take_async_child()
                .expect("the async body notes its child");
            let tail = c.recorder.node(
                crate::typed::Kind::AsyncBlock { child },
                c.compile.types.key_of(fut_ty),
                am,
                body_sp,
            );
            c.recorder.node(
                crate::typed::Kind::Block {
                    value: true,
                    stmts: Vec::new(),
                    tail: Some(tail),
                    tail_if: None,
                },
                c.compile.types.key_of(fut_ty),
                bm,
                body_sp,
            );
            return Ok(c.into_ir(fut_ty));
        }
        let tail_ty = c.compile_block_value(body, Some(ret_ty))?;
        if let Some(t) = tail_ty {
            c.check_body_tail(body, t, ret_ty);
        }
        if !c.recorder.terminated() && ret_ty != TY_NIL && !c.compile.types.is_err(ret_ty) {
            let sp = match ret {
                Some(r) => c.at_any(r.any()),
                None => fn_sp,
            };
            c.compile.build.err(
                sp,
                format!(
                    "missing return: `{}` is `-> {}` but a path reaches the end of the body",
                    c.spelling(fn_name),
                    c.ty_name(ret_ty)
                ),
            );
        }
        Ok(c.into_ir(ret_ty))
    }
}

/// Typecheck one field initializer body (a body of its struct: no caller
/// bindings, the struct's substitution, the field's type as the answer)
/// and answer its typed IR.
impl FnCompiler<'_, '_> {
    pub(crate) fn field_init_ir(
        compile: &mut Compile<'_>,
        subst: &[(crate::vocab::Name, TypeId)],
        sty: TypeId,
        owner: InFile<AnyHandle>,
        init_node: InFile<Handle<FieldDeclNode>>,
    ) -> TcResult<TypedIr> {
        let field_file = init_node.file;
        let field_sp = init_node.span(compile.scope.files());
        let init_expr = init_node.get(compile.scope.files()).init.ok_or(())?;
        let Some(data) = compile
            .build
            .decls()
            .iter()
            .find(|d| {
                d.key.module == owner.file
                    && d.key.node.kind == owner.value.kind
                    && d.key.node.idx == owner.value.idx
            })
            .cloned()
        else {
            return Err(());
        };
        let mut struct_bounds = Vec::new();
        {
            let any = rut_ast::AnyHandle {
                kind: data.key.node.kind,
                idx: data.key.node.idx,
            };
            if let Some(h) = any.downcast::<rut_ast::StructNode>() {
                let m = data.key.module;
                struct_bounds = h
                    .get(compile.scope.ast(m))
                    .requires
                    .iter()
                    .map(|(g, t)| (compile.scope.ir_name(m, *g), InFile::new(m, *t)))
                    .collect();
            }
        }
        let env = TyEnv::new(
            compile,
            TyEnvIn {
                subst: subst.to_vec(),
                self_ty: Some(sty),
                current_struct: Some(data.name.id),
                bounds: struct_bounds,
            },
        );
        let mut c = FnCompiler::new(compile, env, field_sp.range(0, 0), field_file);
        let (fields, _, _, _, _) = c.record_field_list(sty, field_sp)?;
        let (fname, fty) = fields
            .iter()
            .find_map(|(name, ty, _, node)| {
                (*node == Some(init_node)).then(|| (name.text.to_string(), *ty))
            })
            .ok_or(())?;
        c.env.set_ret(fty);
        let t = c.compile_expr(init_expr, Some(fty))?;
        if t != fty
            && !c.compile.types.is_err(t)
            && !c.compile.types.is_err(fty)
            && !c.placeholder_mentions(t)
            && !c.placeholder_mentions(fty)
        {
            c.compile.build.err(
                c.at_any(init_expr.any()),
                format!(
                    "field `{fname}` initializer is `{}`, `{}` expected",
                    c.ty_name(t),
                    c.ty_name(fty)
                ),
            );
        }
        c.into_ir(fty).ok_or(())
    }
}
