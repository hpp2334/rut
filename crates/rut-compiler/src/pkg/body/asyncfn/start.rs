//! The start wrappers and the crossed-export lane: an exported async function crosses through its own wrapper fn.

use super::mint::Layout;
use super::*;

// ---- the crossed-export lane (plan10 phase 3): `export async function` ----
//
// An exported async function crosses through its START WRAPPER — the
// owner-side materialization of the sugar law's call shape
// (`async function f(p) -> T` ≡ `fn f(p) -> Future<T> { mint the frame;
// return it }`): declared params into a fresh frame's LOCALS_BASE
// fields, the s0 checkpoint armed, the frame cell the answer. The
// export row spells the REAL `is_async` and the ANSWER type (the
// host-row convention) with `local` naming the wrapper, so the
// importer's call is the ordinary cross-package Call; the driven half
// stays the exporter's woven body, reached through the frame's yield
// slot exactly as for a local call. The spike's verdict (recorded in
// the phase commit): the WEAVE cannot cross to the importer — the
// cell-backed-locals law grows the frame type while the OWNER's body
// compiles, so an importer-minted frame under-sizes the driven half's
// field ops; the wrapper keeps every mint in the unit that knows the
// layout.

/// Materialize the start wrapper of one exported async function: the
/// plain fn the export row's `local` names. `params`/`ret` are the
/// DECLARED signature the caller resolved for the row (one
/// resolution, one spelling). Idempotent per woven fid — the
/// wrapper is one body per export, whatever the local call traffic
/// wove first.
#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
pub(crate) fn ensure_async_start(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    name: IdentId,
    fid: u32,
    params: Vec<TypeId>,
    ret: TypeId,
) -> u32 {
    if let Some(s) = types.mint_mut().start_of(fid) {
        return s;
    }
    let layout = types
        .mint_registry()
        .async_layout_of(fid)
        .expect("the export's woven layout (the eager root wove it)");
    let fut_ty = types.mk_future(build, scope, names, emit, ret);
    // regs: r0.. the argument values (the CALL ABI — args land at
    // 0..n), then the frame, then the s0 staging register
    let n = params.len();
    let mut regs = params.clone();
    regs.push(layout.frame_ty);
    regs.push(layout.ckpt_ty);
    regs.push(fut_ty);
    let frame = n as u16;
    let ckpt = (n + 1) as u16;
    let fut = (n + 2) as u16;
    let mut code = Vec::with_capacity(2 * n + 5);
    code.push(Op::NewCell {
        dst: frame,
        ty: layout.frame_ty,
    });
    for (i, p) in params.iter().enumerate() {
        code.push(Op::SetF {
            obj: frame,
            field: af::LOCALS_BASE + i as u32,
            val: i as u16,
            repr: types.table().repr_of(*p),
        });
    }
    code.push(Op::EnumNew {
        dst: ckpt,
        ty: layout.ckpt_ty,
        member: 0,
    });
    code.push(Op::SetF {
        obj: frame,
        field: af::STATE_FIELD,
        val: ckpt,
        repr: types.table().repr_of(layout.ckpt_ty),
    });
    // the crossing's value is the core `Future<T>` struct over the
    // armed frame — the hidden slot box is the engine's handle
    code.push(Op::Box {
        dst: frame,
        val: frame,
        ty: layout.frame_ty,
    });
    code.push(Op::NewCell {
        dst: fut,
        ty: fut_ty,
    });
    code.push(Op::SetF {
        obj: fut,
        field: af::FUTURE_H_FIELD,
        val: frame,
        repr: Repr::Ref,
    });
    code.push(Op::Ret { val: Some(fut) });
    let sname: Box<str> = format!("{}{}", af::START_PREFIX, scope.fn_text(name)).into();
    let sfid = build.append(rut_ir::program::FuncCode {
        name: sname,
        regs,
        params,
        ret: fut_ty,
        n_captures: 0,
        argv: vec![],
        labels: vec![],
        code,
        spans: vec![],
        pos: vec![],
        host: None,
    });
    types.mint_mut().record_start(fid, sfid);
    sfid
}

/// The crossed call's ANNOTATION layout (plan10 phase 3): the frame and
/// checkpoint rows the importing register statically spells. The
/// runtime cell is the EXPORTER's (its start wrapper minted it — full
/// layout, body locals included); these rows carry the fixed engine
/// prefix plus the declared params, exactly what the await's field ops
/// verify against. No vtable fill: the yield slot's fill belongs to the
/// exporter's own frame row (its unit laid it), and the driving loop
/// dispatches by the cell's dynamic type. Idempotent per (file, fn) —
/// the host lane's mint law.
fn ensure_crossed_async(
    scope: &PkgScope,
    m: ModuleId,
    types: &mut Types,
    name: IdentId,
    ef: &crate::pkg::scope::ForeignFn,
) -> Layout {
    let key = (crate::pkg::scope::Site::Module(m), name);
    if let Some(l) = types.mint_registry().crossed_layout_of(key) {
        return l;
    }
    let field = |_scope: &PkgScope, _types: &mut Types, name: String, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let ckpt_label: Box<str> = format!("{}{}", af::CKPT_PREFIX, ef.name.text).into();
    let s0 = rut_ir::Name::new(rut_ir::sym::CKPT, "#s0");
    let ckpt_name = rut_ir::Name::new(rut_ir::sym::CKPT, ckpt_label);
    let ckpt_ty = types.push_row(RutType {
        name: ckpt_name,
        inst: None,
        kind: TyKind::Enum {
            members: vec![(s0, 0)],
        },
    });
    // the fixed engine prefix, then the declared params — the field
    // INDICES the await's ops spell; the names stay engine-reserved
    // (the consumer has no param names — the exports carry types)
    let mut fields = vec![
        field(scope, types, "state".into(), ckpt_ty),
        field(scope, types, "cancelled".into(), TY_BOOL),
        field(scope, types, "awaiter".into(), TY_OPAQUE),
        field(scope, types, "pending".into(), TY_OPAQUE),
        field(scope, types, "answer".into(), ef.ret),
    ];
    for (i, p) in ef.params.iter().enumerate() {
        fields.push(field(scope, types, format!("#arg{i}"), *p));
    }
    let frame_label: Box<str> = format!("{}{}", af::FRAME_PREFIX, ef.name.text).into();
    let frame_name = rut_ir::Name::new(rut_ir::sym::FRAME, frame_label);
    let frame_ty = types.push_row(RutType {
        name: frame_name,
        inst: None,
        kind: TyKind::AsyncFrame {
            fields,
            host: false,
        },
    });
    types.mk_future_inst(sym::FUTURE, ef.ret);
    let l = Layout { frame_ty, ckpt_ty };
    types.mint_mut().record_crossed_layout(key, l);
    l
}

/// The crossed async call site (`compile_free_fn_call`'s foreign arm,
/// the non-host `is_async` split): an ordinary cross-package Call into
/// the exporter's start wrapper — declared params in, the armed frame
/// cell out — typed as the closed `Future<ret>` struct. The register
/// keeps the annotation frame's type (the await's field ops verify
/// against it); the expression's type is the Future the caller sees.
pub(crate) fn compile_crossed_async_call(
    c: &mut FnCompiler,
    name: IdentId,
    ef: &crate::pkg::scope::ForeignFn,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let sp_lo = sp;
    if args.len() != ef.params.len() {
        c.build.err(
            sp,
            format!(
                "call arity: {} args for {} params",
                args.len(),
                ef.params.len()
            ),
        );
        return Err(());
    }
    let mut aregs = Vec::new();
    for (i, a) in args.iter().enumerate() {
        let t = c.compile_expr(*a, Some(ef.params[i]))?;
        if !c.widens(t, ef.params[i]) {
            c.build.err(
                c.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.types.name(t),
                    c.types.name(ef.params[i])
                ),
            );
        }
        aregs.push(c.code.last_reg());
    }
    // the annotation layout keeps the frame/ckpt rows in the unit (the
    // await unwraps the struct's `h` box; the rows are unused here)
    let _layout = ensure_crossed_async(c.pkg_scope, c.module(), c.types, name, ef);
    // the crossing: the exporter's start wrapper answers the armed
    // core `Future<ret>` struct cell
    let future_ty = c
        .types
        .mk_future(c.build, c.pkg_scope, c.names, c.emit, ef.ret);
    let frame = c.new_reg(future_ty);
    {
        let (argv_off, argc) = c.pool_args(&aregs);
        c.emit(
            Op::Call {
                func: ef.func,
                argv_off,
                argc,
                dst: frame,
            },
            sp_lo,
        );
    }
    c.code.set_last_reg(frame);
    Ok(future_ty)
}
