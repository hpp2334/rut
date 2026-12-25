//! The async call sites: the `async function` call, the `async { }` block and its weaved body, and the shared frame mint.

use super::host::wrap_frame;
use super::mint::{ensure_layout, AsyncBlockSig, Layout};
use super::weave::weave_async_body_infer;
use super::*;

/// The frame's answer-lane type (the producer's `T`).
fn answer_ty_of_layout(types: &Types, layout: &Layout) -> TypeId {
    match types.table().kind(layout.frame_ty) {
        TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
            .get(af::ANSWER_FIELD as usize)
            .map(|f| f.ty)
            .unwrap_or(TY_NIL),
        _ => TY_NIL,
    }
}

/// The async call site (`compile_free_fn_call`'s is_async arm): mint
/// the frame cell, store the argument values, arm the entry state —
/// the call's value IS the frame, typed as the closed `Future<ret>`
/// struct (the call's answer is the frame's answer lane; the register
/// keeps the frame's own type for the field ops the await emits).
pub(crate) fn compile_async_call(
    c: &mut FnCompiler,
    _name: rut_ast::Name,
    fnode: InFile<Handle<FnNode>>,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let fd = fnode.get(c.pkg_scope.files()).clone();
    let sp_lo = sp;
    if !fd.generics.is_empty() {
        c.build
            .err(sp, "generic async functions are not woven in this build");
        return Err(());
    }
    if args.len() != fd.params.len() {
        c.build.err(
            sp,
            format!(
                "call arity: {} args for {} params",
                args.len(),
                fd.params.len()
            ),
        );
        return Err(());
    }
    // compile the args against the declared parameter types. The
    // trait-typed parameters' origins ride the Inst — the woven body's
    // param bindings read them (origin counting), so a boxed argument
    // with a single tracked origin re-binds statically inside the body;
    // untracked boxes stay vtable-dispatched (their fills were proved
    // at their boxing sites). The CALLEE's annotations resolve under
    // ITS file's scope — the window names it; the args themselves are
    // the caller's nodes and compile in its scope.
    let param_tys: Vec<TypeId> = c.in_module(fnode.file, |c| {
        fd.params
            .iter()
            .map(|&p| c.param_ty(p).map_or(TY_I32, |t| c.resolve_type_now(t)))
            .collect()
    });
    let mut aregs = Vec::new();
    let mut atys = Vec::new();
    let mut origins = Vec::new();
    for (i, a) in args.iter().enumerate() {
        let pt = param_tys[i];
        let t = c.compile_expr(*a, Some(pt))?;
        if !c.widens_val(*a, t, pt) {
            c.build.err(
                c.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.types.name(t),
                    c.types.name(pt)
                ),
            );
        }
        aregs.push(c.code.last_reg());
        atys.push(pt);
        if matches!(c.types.table().kind(pt), TyKind::IfaceObj { .. }) {
            if !matches!(c.types.table().kind(t), TyKind::IfaceObj { .. }) {
                origins.push(t);
            } else {
                let tracked = match a {
                    ExprRef::Path(ph) if ph.get(c.ast()).segs.len() == 1 => {
                        c.fn_scope.origins_of(ph.get(c.ast()).segs[0].name.ident)
                    }
                    _ => Vec::new(),
                };
                if tracked.len() == 1 {
                    origins.push(tracked[0]);
                }
            }
        }
    }
    let inst = crate::pkg::state::Inst {
        key: crate::pkg::state::FnKey::Free(c.pkg_scope.in_pkg(fnode)),
        subst: vec![],
        iface_origins: origins,
    };
    let fid = crate::pkg::mono::ensure_inst(c.pkg_scope, c.types, c.build, inst.clone());
    if c.types.mint_registry().async_layout_of(fid).is_none() {
        crate::pkg::mono::compile_queue(c.pkg_scope, c.names, c.emit, c.types, c.build, inst)?;
    }
    // the weave's own legality ran above (the declaration-level law,
    // generics) — its diagnostics precede the call-shape checks
    let layout = c.types.mint_registry().async_layout_of(fid).ok_or(())?; // the weave failed (diagnostics recorded)
    let ret_ty = answer_ty_of_layout(c.types, &layout);
    mint_frame(c, layout, &aregs, &atys, sp_lo);
    // the call's type IS the closed `Future<ret>` struct — generic
    // inference (`launch_future(work())` binding `T := nil`) unifies
    // through the element, structurally
    Ok(c.types
        .mk_future(c.build, c.pkg_scope, c.names, c.emit, ret_ty))
}

/// The `async { }` block call site (the async primitive, v20):
/// captures by value per the capture law, weaves the block body into
/// its own frame fn (the same machinery an `async function` body uses), and
/// mints the frame — the expression's value, typed `Future<T>`.
///
/// The answer type: the expected type's element in an annotated
/// position (`let f: Future<str> = async { .. }`, a `select2` arm),
/// else the unified `return` types of an inference weave. `return` in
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
    // for-of emit closure's law. Cell-backed captures pool the SHARED
    // cell; the rest copy their current value (the capture law).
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
    let mut caps: Vec<(rut_ir::Name, TypeId)> = Vec::new();
    let mut cap_regs: Vec<u16> = Vec::new();
    for n in referenced {
        if caps.iter().any(|(cn, _)| cn.id == n) {
            continue;
        }
        if let Some(l) = c.fn_scope.lookup(n).cloned() {
            caps.push((l.name().clone(), l.ty()));
            cap_regs.push(c.read_local(&l, sp));
        }
    }
    // the two-pass weave: pass 1 records the returns' found types
    // (infer), the call site unifies them into the answer type, pass 2
    // re-weaves against it — unless the expected type already named it.
    // The Inst carries the creation site's substitution (one async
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
    let body = InFile::new(node.file, body);
    let plan = |ret: TypeId, infer: bool| AsyncBlockSig {
        body,
        caps: caps.clone(),
        ret,
        infer,
    };
    c.types
        .mint_mut()
        .record_block_sig(fid, plan(guess, expected_elem.is_none()));
    if c.types.mint_registry().async_layout_of(fid).is_none() {
        crate::pkg::mono::compile_queue(
            c.pkg_scope,
            c.names,
            c.emit,
            c.types,
            c.build,
            inst.clone(),
        )?;
    }
    if c.build.diags().len() > diags_before {
        return Err(()); // the weave's diagnostics surfaced once
    }
    let elem = match expected_elem {
        Some(e) => e,
        None => {
            let founds = c
                .types
                .mint_mut()
                .take_block_founds(fid)
                .unwrap_or_default();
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
    // pass 2: the found answer re-weaves (checks now armed). The
    // expected-typed path weaves once, checked from the start.
    if expected_elem.is_none() {
        c.types.mint_mut().record_block_sig(fid, plan(elem, false));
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
    let Some(layout) = c.types.mint_registry().async_layout_of(fid) else {
        return Err(()); // unreachable — the weave minted it
    };
    mint_frame(
        c,
        layout,
        &cap_regs,
        &caps.iter().map(|(_, t)| *t).collect::<Vec<_>>(),
        sp,
    );
    Ok(c.types
        .mk_future(c.build, c.pkg_scope, c.names, c.emit, elem))
}

/// The weaved body of one `async { }` block instantiation: the mint
/// plan supplies captures + answer; the shared weave does the rest.
pub(crate) fn compile_async_block_fn<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
    fid: u32,
    node: InFile<Handle<AsyncBlockNode>>,
) -> TcResult<()> {
    let Some(sig) = types.mint_registry().block_sig_of(fid) else {
        return Ok(()); // no plan — the block was never a call site
    };
    let label = format!("#async@{}", node.value.index());
    let id = crate::pkg::state::intern(names, &label);
    let name = rut_ir::Name::new(id, label);
    let layout = ensure_layout(scope, types, fid, name.clone(), sig.ret, sig.caps.clone());
    weave_async_body_infer(
        scope,
        names,
        emit,
        node.file,
        types,
        build,
        fid,
        name,
        layout,
        sig.body,
        sig.caps,
        Vec::new(),
        sig.infer,
    )
}

/// The shared mint: a zeroed frame cell, the producer's values into the
/// LOCALS_BASE fields, the s0 state armed — the call's value IS the
/// frame (the register keeps the frame's own type; the expression's
/// type is the `Future<T>` the caller sees).
fn mint_frame(
    c: &mut FnCompiler,
    layout: Layout,
    vals: &[u16],
    tys: &[TypeId],
    sp_lo: ModuleFileSpan,
) {
    let frame = c.new_reg(layout.frame_ty);
    c.emit(
        Op::NewCell {
            dst: frame,
            ty: layout.frame_ty,
        },
        sp_lo,
    );
    for (i, &r) in vals.iter().enumerate() {
        let field = af::LOCALS_BASE + i as u32;
        let repr = c.types.table().repr_of(tys[i]);
        c.emit(
            Op::SetF {
                obj: frame,
                field,
                val: r,
                repr,
            },
            sp_lo,
        );
    }
    let e = c.new_reg(layout.ckpt_ty);
    c.emit(
        Op::EnumNew {
            dst: e,
            ty: layout.ckpt_ty,
            member: 0,
        },
        sp_lo,
    );
    c.emit(
        Op::SetF {
            obj: frame,
            field: af::STATE_FIELD,
            val: e,
            repr: c.types.table().repr_of(layout.ckpt_ty),
        },
        sp_lo,
    );
    // the call's value is core's `Future<T>` struct over the frame (the
    // engine's representation behind the surface spelling)
    let elem = answer_ty_of_layout(c.types, &layout);
    wrap_frame(c, frame, layout.frame_ty, elem, sp_lo);
}
