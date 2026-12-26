//! The `async { }` block: the lambda-lane body and its cold mint. The
//! block's body is an ordinary function (no declared params, the
//! captures as its tail params), compiled under `FnKey::AsyncBlock`
//! through the lambda path; the creation site records the capture
//! list, runs the two-pass answer inference, and mints the future —
//! the expression's value, typed `Future<T>`.

use super::*;
use crate::pkg::body::code::FuncShape;

/// The async block call site (`ExprKind::AsyncBlock`): captures by
/// value per the capture law (the block's body compiles through the
/// lambda lane over them), the two-pass answer inference, and ONE
/// `Op::MakeFuture` over the block's fid — the call's value is the
/// cold `Future<T>` cell.
///
/// The answer type: the expected type's element in an annotated
/// position (`let f: Future<str> = async { .. }`, a `select2` arm),
/// else the unified `return` types of an inference pass. `return` in
/// the block is the FUTURE's answer, not any enclosing fn's.
pub(crate) fn compile_async_block(
    c: &mut FnCompiler,
    node: InFile<Handle<AsyncBlockNode>>,
    expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let body = node.get(c.pkg_scope.files()).body;
    // expected flow-in: a `Future<elem>` context names the answer
    let expected_elem = expected.and_then(|e| c.types.future_elem(e));
    // capture analysis: names in the block that resolve to ENCLOSING
    // locals (the block's own bindings never reach this table) — the
    // lambda's capture law. Cell-backed captures pool the SHARED cell;
    // the rest copy their current value.
    let mut referenced = Vec::new();
    referenced.extend(capture::referenced_names(
        c.pkg_scope,
        c.module(),
        c.names,
        c.emit,
        c.types,
        c.build,
        c.env.subst(),
        ExprRef::Block(body),
    ));
    let mut caps: Vec<Capture> = Vec::new();
    let mut cap_regs: Vec<u16> = Vec::new();
    for n in referenced {
        if caps.iter().any(|cp| cp.name.id == n) {
            continue;
        }
        if let Some(l) = c.fn_scope.lookup(n).cloned() {
            if l.cell().is_some() {
                // promoted: pool the SHARED CELL — the block's parameter
                // carries the cell handle, reads and writes route
                // through it, both frames stay linked
                caps.push(Capture {
                    name: l.name().clone(),
                    ty: l.ty(),
                    is_const: l.is_const(),
                    cell: l.cell(),
                    origins: l.origins().to_vec(),
                });
                cap_regs.push(l.reg());
            } else {
                // the immediate-slot copy: primitives/nil/fn copy their
                // slot, ref-headed values cross as handles
                let cap_reg = c.read_local(&l, sp);
                caps.push(Capture {
                    name: l.name().clone(),
                    ty: l.ty(),
                    is_const: l.is_const(),
                    cell: None,
                    origins: l.origins().to_vec(),
                });
                cap_regs.push(cap_reg);
            }
        }
    }
    // the two-pass inference: pass 1 records the returns' found types
    // (infer), the call site unifies them into the answer type, pass 2
    // re-compiles against it — unless the expected type already named
    // it. The Inst carries the creation site's substitution (one async
    // block node compiles once per enclosing generic substitution) and
    // the sig keys by the instantiation's fid.
    let inst = crate::pkg::state::Inst {
        key: crate::pkg::state::FnKey::AsyncBlock(c.pkg_scope.in_pkg(node)),
        subst: c.env.subst().to_vec(),
        iface_origins: vec![],
    };
    let fid = crate::pkg::mono::ensure_inst(c.pkg_scope, c.types, c.build, inst.clone());
    let diags_before = c.build.diags().len();
    let guess = expected_elem.unwrap_or(TY_NIL);
    // the plan: the capture list rides the lambda tables, the sig rides
    // the block tables
    c.build.record_lambda(fid, caps.clone());
    c.build
        .record_lambda_sig(fid, (Vec::new(), guess, c.env.subst().to_vec()));
    c.build.record_block_sig(
        fid,
        AsyncBlockSig {
            ret: guess,
            infer: expected_elem.is_none(),
        },
    );
    crate::pkg::mono::compile_queue(c.pkg_scope, c.names, c.emit, c.types, c.build, inst.clone())?;
    if c.build.diags().len() > diags_before {
        return Err(()); // the first pass's diagnostics surfaced once
    }
    let elem = match expected_elem {
        Some(e) => e,
        None => {
            let founds = c.build.take_block_founds(fid).unwrap_or_default();
            let mut first: Option<TypeId> = None;
            let mut bad: Option<(TypeId, TypeId)> = None;
            for f in founds {
                match first {
                    None => first = Some(f),
                    Some(t) if t != f => {
                        bad = Some((t, f));
                        break;
                    }
                    _ => {}
                }
            }
            if let Some((a, b)) = bad {
                // the quiet-audit law: a poison return already
                // diagnosed at its own failure — the disagreement
                // against `<err>` stays silent
                if !c.types.is_err(a) && !c.types.is_err(b) {
                    c.build.err(sp, format!(
                        "an async block's returns disagree — `{}` and `{}` (the answer is ONE type; annotate the binding to pin it)",
                        c.types.name(a),
                        c.types.name(b)
                    ));
                    return Err(());
                }
            }
            first.unwrap_or(TY_NIL)
        }
    };
    // pass 2: the found answer re-compiles (checks now armed). The
    // expected-typed path compiled once, checked from the start.
    if expected_elem.is_none() {
        c.build.record_block_sig(
            fid,
            AsyncBlockSig {
                ret: elem,
                infer: false,
            },
        );
        crate::pkg::mono::compile_queue(
            c.pkg_scope,
            c.names,
            c.emit,
            c.types,
            c.build,
            inst.clone(),
        )?;
        if c.build.diags().len() > diags_before {
            return Err(());
        }
    }
    // the mint: ONE `Op::MakeFuture` over the block's fid — the
    // captures are the pooled arguments (the callee's tail params)
    Ok(super::call::make_future(c, fid, &cap_regs, elem, sp))
}

/// The body of one `async { }` block instantiation: the block plan
/// supplies the answer + the infer flag, the capture list rides the
/// lambda tables — the lambda path does the rest. This is
/// `FnCompiler::compile_lambda_fn`'s block twin: no declared params
/// (the captures are the whole parameter list), the block IS the body.
pub(crate) fn compile_async_block_fn<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
    fid: u32,
    node: InFile<Handle<AsyncBlockNode>>,
) -> TcResult<()> {
    let Some(sig) = build.block_sig(fid) else {
        return Ok(()); // no plan — the block was never a call site
    };
    let caps = build.lambda_captures(fid);
    let body = node.get(scope.files()).body;
    let sp = node.span(scope.files());
    // the creation site's substitution re-arms this compiler's type
    // env: a block inside a generic function/method resolves
    // annotations against the enclosing generics
    let subst = build.lambda_sig(fid).map(|s| s.2).unwrap_or_default();
    let env = TyEnv::new(
        scope,
        names,
        emit,
        types,
        build,
        TyEnvIn {
            subst,
            self_ty: None,
            current_struct: None,
            bounds: Vec::new(),
            is_async: true,
            block_infer: sig.infer,
        },
    );
    let mut c = FnCompiler::new(
        scope,
        types,
        build,
        names,
        emit,
        env,
        sp.range(0, 0),
        node.file,
    );
    // bind the captures (the block's own tail params) — the lambda
    // path's law, verbatim
    let mut param_tys = Vec::new();
    for cap in &caps {
        let Capture {
            name: n,
            ty: t,
            is_const: m,
            cell: by_cell,
            origins: cap_origins,
        } = cap;
        // a promoted capture's parameter carries the SHARED cell's
        // handle — the local re-binds cell-backed so both frames route
        // through one slot (stay-linked for the binding's scope)
        let reg = c.new_reg(by_cell.unwrap_or(*t));
        match by_cell {
            Some(cty) => c
                .fn_scope
                .bind_cell(n.clone(), reg, *t, *m, cap_origins.clone(), *cty),
            None => c.fn_scope.bind(n.clone(), reg, *t, *m, cap_origins.clone()),
        }
        param_tys.push(by_cell.unwrap_or(*t));
    }
    let ret_ty = sig.ret;
    c.env.set_ret(ret_ty);
    if sig.infer {
        // pass 1: the found types are RECORDED (the call site unifies
        // them into the answer and re-compiles); the code is scratch —
        // pass 2 re-places the fid
        let tail_ty = c.compile_block_value(body, None)?;
        if let Some(t) = tail_ty {
            c.env.note_block_founded(t);
            c.emit(
                Op::Ret {
                    val: Some(c.code.last_reg()),
                },
                sp.range(0, 0),
            );
        } else {
            c.emit(Op::Ret { val: None }, sp.range(0, 0));
        }
    } else {
        // pass 2 (or the expected-typed single pass): the block's TAIL
        // is the answer — the lambda path's law, verbatim
        let tail_ty = c.compile_block_value(body, Some(ret_ty))?;
        if let Some(t) = tail_ty {
            c.emit_body_tail(body, t, ret_ty);
        }
        // the definite-return law: the same one a fn body answers —
        // the quiet-audit law skips a poison answer
        if !c.flow.terminated() && ret_ty != TY_NIL && !c.types.is_err(ret_ty) {
            c.build.err(
                c.at(body),
                format!(
                    "missing return: the `async {{ }}` block is `-> {}` but a path reaches the end of the body",
                    c.types.name(ret_ty)
                ),
            );
        }
        c.emit(Op::Ret { val: None }, sp.range(0, 0));
    }
    let founds = c.env.take_block_founds();
    if sig.infer {
        c.build.record_block_founds(fid, founds);
    }
    let shape = FuncShape {
        name: format!("async@{}", node.value.index()).into(),
        params: param_tys,
        ret: ret_ty,
        n_captures: caps.len() as u32,
    };
    c.finish(fid, shape);
    Ok(())
}
