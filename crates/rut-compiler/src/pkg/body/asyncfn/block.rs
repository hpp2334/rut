//! The async call sites: the `async fn` call, the `async { }` block and its weaved body, and the shared frame mint.

use super::host::wrap_frame;
use super::mint::{ensure_layout, AsyncBlockSig, Layout};
use super::weave::weave_async_body_infer;
use super::*;

/// The frame's answer-lane type (the producer's `T`).
fn answer_ty_of_layout(ctx: &Ctx, layout: &Layout) -> TypeId {
    match ctx.types.kind(layout.frame_ty) {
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
    name: rut_ast::Name,
    fnode: InFile<Handle<FnNode>>,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let fd = fnode.get(c.ctx.files).clone();
    let sp_lo = sp;
    if !fd.generics.is_empty() {
        c.ctx
            .err(sp, "generic async fns are not woven in this build");
        return Err(());
    }
    if args.len() != fd.params.len() {
        c.ctx.err(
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
    // ITS file's scope (this runs before the callee's window opens;
    // the args themselves are the caller's nodes and compile in its
    // scope).
    let saved_mod = c.ctx.cur_mod;
    c.ctx.enter(fnode.file);
    let param_tys: Vec<TypeId> = fd
        .params
        .iter()
        .map(|&p| c.ctx.param_ty(p).map_or(TY_I32, |t| c.resolve_type_now(t)))
        .collect();
    c.ctx.cur_mod = saved_mod;
    let mut aregs = Vec::new();
    let mut atys = Vec::new();
    let mut origins = Vec::new();
    for (i, a) in args.iter().enumerate() {
        let pt = param_tys[i];
        let t = c.compile_expr(*a, Some(pt))?;
        if !c.widens_val(*a, t, pt) {
            c.ctx.err(
                c.ctx.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.ctx.type_name(t),
                    c.ctx.type_name(pt)
                ),
            );
        }
        aregs.push(c.code.last_reg());
        atys.push(pt);
        if matches!(c.ctx.types.kind(pt), TyKind::IfaceObj { .. }) {
            if !matches!(c.ctx.types.kind(t), TyKind::IfaceObj { .. }) {
                origins.push(t);
            } else {
                let tracked = match a {
                    ExprRef::Path(ph) if ph.get(c.ctx.ast()).segs.len() == 1 => {
                        c.scope.origins_of(ph.get(c.ctx.ast()).segs[0].name.ident)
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
        key: crate::pkg::state::FnKey::Free(c.ctx.ir_name(name)),
        subst: vec![],
        iface_origins: origins,
    };
    let fid = c.ctx.ensure_inst(inst.clone());
    if c.ctx.mint.async_layout_of(fid).is_none() {
        c.ctx.compile_queue(inst)?;
    }
    // the weave's own legality ran above (the declaration-level law,
    // generics) — its diagnostics precede the call-shape checks
    let layout = c.ctx.mint.async_layout_of(fid).ok_or(())?; // the weave failed (diagnostics recorded)
    let ret_ty = answer_ty_of_layout(c.ctx, &layout);
    mint_frame(c, layout, &aregs, &atys, sp_lo);
    // the call's type IS the closed `Future<ret>` struct — generic
    // inference (`launch_future(work())` binding `T := nil`) unifies
    // through the element, structurally
    Ok(c.ctx.mk_future(ret_ty))
}

/// The `async { }` block call site (the async primitive, v20):
/// captures by value per the capture law, weaves the block body into
/// its own frame fn (the same machinery an `async fn` body uses), and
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
    let body = node.get(c.ctx.files).body;
    // expected flow-in: a `Future<elem>` context names the answer
    let expected_elem = expected.and_then(|e| c.ctx.future_elem(e));
    // capture analysis: names in the block that resolve to ENCLOSING
    // locals (the block's own bindings never reach this table) — the
    // for-of emit closure's law. Cell-backed captures pool the SHARED
    // cell; the rest copy their current value (the capture law).
    let mut referenced = Vec::new();
    referenced.extend(capture::referenced_names(
        c.ctx,
        c.env.subst(),
        ExprRef::Block(body),
    ));
    let mut caps: Vec<(rut_ir::Name, TypeId)> = Vec::new();
    let mut cap_regs: Vec<u16> = Vec::new();
    for n in referenced {
        if caps.iter().any(|(cn, _)| cn.id == n) {
            continue;
        }
        if let Some(l) = c.scope.lookup(n).cloned() {
            caps.push((l.name().clone(), l.ty()));
            cap_regs.push(c.read_local(&l, sp));
        }
    }
    // the two-pass weave: pass 1 records the returns' found types
    // (infer), the call site unifies them into the answer type, pass 2
    // re-weaves against it — unless the expected type already named it.
    // The Inst carries the creation site's substitution (one async
    // block node compiles once per enclosing generic substitution —
    // the reseeded multi-seed shape) and the sig keys by the
    // instantiation's fid.
    let inst = crate::pkg::state::Inst {
        key: crate::pkg::state::FnKey::AsyncBlock(node),
        subst: c.env.subst().to_vec(),
        iface_origins: vec![],
    };
    let fid = c.ctx.ensure_inst(inst.clone());
    let diags_before = c.ctx.diags.len();
    let guess = expected_elem.unwrap_or(TY_NIL);
    let body = InFile::new(node.file, body);
    let plan = |ret: TypeId, infer: bool| AsyncBlockSig {
        body,
        caps: caps.clone(),
        ret,
        infer,
    };
    c.ctx
        .mint
        .record_block_sig(fid, plan(guess, expected_elem.is_none()));
    if c.ctx.mint.async_layout_of(fid).is_none() {
        c.ctx.compile_queue(inst.clone())?;
    }
    if c.ctx.diags.len() > diags_before {
        return Err(()); // the weave's diagnostics surfaced once
    }
    let elem = match expected_elem {
        Some(e) => e,
        None => {
            let founds = c.ctx.mint.take_block_founds(fid).unwrap_or_default();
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
                if !c.ctx.ty_is_err(a) && !c.ctx.ty_is_err(b) {
                    c.ctx.err(sp, format!(
                        "an async block's returns disagree — `{}` and `{}` (the answer is ONE type; annotate the binding to pin it)",
                        c.ctx.type_name(a),
                        c.ctx.type_name(b)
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
        c.ctx.mint.record_block_sig(fid, plan(elem, false));
        c.ctx.compile_queue(inst.clone())?;
        if c.ctx.diags.len() > diags_before {
            return Err(());
        }
    }
    let Some(layout) = c.ctx.mint.async_layout_of(fid) else {
        return Err(()); // unreachable — the weave minted it
    };
    mint_frame(
        c,
        layout,
        &cap_regs,
        &caps.iter().map(|(_, t)| *t).collect::<Vec<_>>(),
        sp,
    );
    Ok(c.ctx.mk_future(elem))
}

/// The weaved body of one `async { }` block instantiation: the mint
/// plan supplies captures + answer; the shared weave does the rest.
pub(crate) fn compile_async_block_fn(
    ctx: &mut Ctx,
    fid: u32,
    node: InFile<Handle<AsyncBlockNode>>,
) -> TcResult<()> {
    let Some(sig) = ctx.mint.block_sig_of(fid) else {
        return Ok(()); // no plan — the block was never a call site
    };
    let label = format!("#async@{}", node.value.index());
    let id = ctx.intern(&label);
    let name = rut_ir::Name::new(id, label);
    let layout = ensure_layout(ctx, fid, name.clone(), sig.ret, sig.caps.clone());
    weave_async_body_infer(
        ctx,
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
        let repr = c.ctx.types.repr_of(tys[i]);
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
            repr: c.ctx.types.repr_of(layout.ckpt_ty),
        },
        sp_lo,
    );
    // the call's value is core's `Future<T>` struct over the frame (the
    // engine's representation behind the surface spelling)
    let elem = answer_ty_of_layout(c.ctx, &layout);
    wrap_frame(c, frame, layout.frame_ty, elem, sp_lo);
}
