//! The async weave: an `async fn(..)` (or an `async { }` block)
//! compiles into the hidden frame's driven half — the
//! frame IS the coroutine, the body becomes its `yield`, and the
//! exports answer the closed `Future<T>` struct (v20: no trait, no
//! impl row — the struct's designated slot row is the layout binding).
//!
//! The woven FuncCode (one per async fn, existing ops only):
//!
//! ```text
//! entry:  jmp l_dispatch
//! s0:     cancelled-probe → drop path | restore locals → BODY
//!            … await expansion at each await site:
//!               getf  state←fut          ; the done probe (null = done)
//!               br    state → drive, ready
//!            drive:  calli fut.yield(frame)  ; cold-poll one step
//!               getf  state←fut
//!               br    state → park, ready
//!            park:  setf fut.awaiter←frame ; setf frame.pending←fut
//!               enumnew sK ; setf frame.state←sK
//!               ret                       ; suspension — the frame parks
//!            sK:  cancelled-probe → drop path | clear pending edges
//!               → restore locals → the continuation
//!            drop: setf state←null ; drop ref locals (reverse order) ; ret
//! done:   setf state←null                  ; completion discards the value
//!         ret
//! l_retire: ret                            ; a re-drive of a finished frame
//! l_dispatch: getf state←frame ; brtable state [s0..sK] default l_retire
//! ```
//!
//! Laws this file implements: the frame-is-the-context law (the
//! frame's state field IS the checkpoint; the yield ABI carries the
//! frame alone — no cx exists), the total park-spill law (a mirrored
//! binding rides its field, every other register in use rides the
//! frame's park-spill run — `emit_park_spill`/`emit_restore` — so the
//! park's `Ret` releases nothing the body still needs), and
//! cancellation as the frame's own flag (abort flags the frame; the
//! resumed probe at its checkpoint runs the drop path in reverse
//! binding order).

use super::code::FuncShape;
use super::mint::{ensure_layout, patch_members, Layout};
use super::*;

/// The async weave's per-body state, sealed in this file (BC2): the
/// frame edge, the infer-pass flag and its harvest.
pub(crate) struct Weave {
    /// the woven frame — `None` while a plain body compiles
    frame: Option<AsyncFrame>,
    /// the async block's infer pass (v20): `return` records the found
    /// type instead of checking it, so the block's `T` unifies after the
    /// first weave; the final weave re-runs with `false`
    infer: bool,
    /// the infer pass's harvest: each `return`'s found type, in order
    founds: Vec<TypeId>,
    /// the widest park's entry register top — the spill run's length
    spill_top: u16,
}

/// The woven frame's edges — what `Weave::attach` consumes (BC4: the
/// frame's register is allocated after `new`, so it arrives through ONE
/// named door, called once per body). Open record.
pub(crate) struct WeaveFrame {
    /// argv[0] — the hidden frame cell (register 0 by construction)
    pub(crate) reg: u16,
    /// the engine-minted frame type (locals patch its field list as
    /// bindings compile — the `mk_data_inst` in-place law)
    pub(crate) ty: TypeId,
    /// the checkpoint enum: `s0` plus one member per await; the member
    /// list is patched after the body compiles
    pub(crate) ckpt_ty: TypeId,
    /// the first frame field a body binding may take
    /// (`LOCALS_BASE` + the producer's fields)
    pub(crate) first_field: u32,
}

/// The woven frame's per-body state. The fields are this file's (BC2);
/// questions go through the `Weave` doors.
#[derive(Clone)]
struct AsyncFrame {
    /// argv[0] — the hidden frame cell (register 0 by construction)
    frame_reg: u16,
    /// the engine-minted frame type (locals patch its field list as
    /// bindings compile — the `mk_data_inst` in-place law)
    frame_ty: TypeId,
    /// the checkpoint enum: `s0` plus one member per await; the member
    /// list is patched after the body compiles
    ckpt_ty: TypeId,
    /// next checkpoint index to assign (1 — `s0` is the entry state)
    next_state: u32,
    /// next frame field index for a binding (`LOCALS_BASE` + params)
    next_field: u32,
    /// each await's resume-arm label, in state order — the dispatch
    /// table reads it after the body compiles
    arm_labels: Vec<u32>,
}

impl Weave {
    pub(crate) fn new(infer: bool) -> Weave {
        Weave {
            frame: None,
            infer,
            founds: Vec::new(),
            spill_top: 0,
        }
    }

    /// `true` while a body weaves — the frame edge exists.
    pub(crate) fn is_woven(&self) -> bool {
        self.frame.is_some()
    }

    /// The frame cell's register. `0` outside a weave (today's
    /// `unwrap_or(0)`).
    pub(crate) fn frame_reg(&self) -> u16 {
        self.frame.as_ref().map(|f| f.frame_reg).unwrap_or(0)
    }

    /// The checkpoint enum the await sites patch. `None` outside a
    /// weave.
    pub(crate) fn ckpt_ty(&self) -> Option<TypeId> {
        self.frame.as_ref().map(|f| f.ckpt_ty)
    }

    /// The await site's checkpoint: answers this park's state index and
    /// records the resume arm's label in state order. `None` outside a
    /// weave.
    pub(crate) fn reserve_arm(&mut self, label: u32) -> Option<u32> {
        let f = self.frame.as_mut()?;
        let k = f.next_state;
        f.next_state = k + 1;
        f.arm_labels.push(label);
        Some(k)
    }

    /// The frame's attach (BC4): the register is allocated after `new`
    /// and arrives here through ONE door, called once per body.
    pub(crate) fn attach(&mut self, w: WeaveFrame) {
        self.frame = Some(AsyncFrame {
            frame_reg: w.reg,
            frame_ty: w.ty,
            ckpt_ty: w.ckpt_ty,
            next_state: 1,
            next_field: w.first_field,
            arm_labels: Vec::new(),
        });
    }

    /// A binding's frame field (BC7 — the recipe's ONE home): answers
    /// the next field index and grows the frame type in the same
    /// breath. The two callers ask `is_woven()` first; with no frame
    /// the door answers the binding table's no-field sentinel.
    pub(crate) fn alloc_field(&mut self, types: &mut Types, name: rut_ir::Name, ty: TypeId) -> u32 {
        let Some(f) = self.frame.as_mut() else {
            return u32::MAX; // the binding table's no-field sentinel
        };
        let field = f.next_field;
        f.next_field += 1;
        // the frame type's field list grows with the body (the
        // mk_data_inst in-place patch law): NewCell reads the
        // final list at runtime
        crate::pkg::body::asyncfn::append_frame_field(types, f.frame_ty, name, ty);
        field
    }

    /// Record a park's register top: the run covers the widest park.
    pub(crate) fn note_park(&mut self, top: u16) {
        if top > self.spill_top {
            self.spill_top = top;
        }
    }

    /// Place the frame's park-spill run (one slot per register index
    /// `1..=spill_top`, typed by its register) and answer its base field.
    pub(crate) fn place_spill_run(
        &mut self,
        names: &mut Interner,
        types: &mut Types,
        ty_of: impl Fn(u16) -> TypeId,
    ) -> Option<u32> {
        let top = self.spill_top;
        if top == 0 {
            return None;
        }
        let f = self.frame.as_mut()?;
        let base = f.next_field;
        let frame_ty = f.frame_ty;
        f.next_field += top as u32;
        for r in 1..=top {
            let name = rut_ir::Name::new(
                crate::pkg::state::intern(names, "#park"),
                format!("r{r}").into_boxed_str(),
            );
            let ty = ty_of(r);
            append_frame_field(types, frame_ty, name, ty);
        }
        Some(base)
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The sealed argument's answer type — the compile-time mirror of
    /// what the engine rows read at runtime: `opaque(f)` seals ONE
    /// future (a plain path is the only spelling the typed surface
    /// gives), and a `Future<E>` binding answers `E` (the
    /// `Future<E>` keying), a `[Future<E>]` cohort `E` off its
    /// element. `None` = not that shape — the caller diagnoses.
    pub(crate) fn sealed_answer_ty(&mut self, e: ExprRef) -> Option<TypeId> {
        let ExprRef::Call(ch) = e else {
            return None;
        };
        let (callee, args) = {
            let n = ch.get(self.ast());
            (n.callee, n.args.clone())
        };
        if args.len() != 1 {
            return None;
        }
        let ExprRef::Path(ph) = callee else {
            return None;
        };
        let segs = ph.get(self.ast()).segs.clone();
        if segs.len() != 1 || segs[0].name.ident != sym::OPAQUE {
            return None;
        }
        let ExprRef::Path(ih) = args[0] else {
            return None;
        };
        let isegs = ih.get(self.ast()).segs.clone();
        if isegs.len() != 1 || !isegs[0].generics.is_empty() {
            return None;
        }
        let t = self.fn_scope.lookup(isegs[0].name.ident)?.ty();
        self.future_answer_ty(t)
    }

    /// The `Future<E>` answer behind `t`: an array's element first (the
    /// cohort spelling), then — for a MINTED weave's Future row — the
    /// minting frame's own ANSWER lane, then the `Future<E>` elem keying
    /// (`mk_future`'s own record). The mint lane answers first because
    /// the runtime derive reads the child FRAME's answer lane: the
    /// Future struct's `h` box erases the element, so same-spelling
    /// composite rows share one structurally-deduped Future row whose
    /// `future_elems` entry is last-writer-wins (a carried row's
    /// substitution can overwrite the mint's composite) — the mint
    /// record is the id the runtime will actually see.
    fn future_answer_ty(&self, t: TypeId) -> Option<TypeId> {
        match self.types.table().kind(t) {
            TyKind::Array { elem } => self.future_answer_ty(*elem),
            _ => {
                if let Some(frame) = self.types.mint_registry().frame_of_fut(t) {
                    if let Some(lane) = self.mint_answer_lane(frame) {
                        return Some(lane);
                    }
                }
                self.types.future_elems().get(&t).copied()
            }
        }
    }

    /// A minted frame's ANSWER lane — the composite the mint laid in the
    /// frame's fixed answer field (the same mechanical read the engine's
    /// `answer_ty_of` performs at runtime).
    fn mint_answer_lane(&self, frame: TypeId) -> Option<TypeId> {
        match self.types.table().kind(frame) {
            TyKind::AsyncFrame { fields, .. } => fields
                .get(rut_ir::async_frame::ANSWER_FIELD as usize)
                .map(|f| f.ty),
            _ => None,
        }
    }

    /// The woven body's `return`: the value lands in the frame's
    /// ANSWER lane (the awaiting frame's resume arm reads it), then
    /// the frame retires exactly like the body-end completion —
    /// answer BEFORE state, or the woken awaiter reads a null (the
    /// value half). The statement compiler dispatches here
    /// (`self.weave.is_woven()`); a plain body's `return` never does.
    pub(crate) fn emit_async_return(
        &mut self,
        value: Option<ExprRef>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let f = self
            .weave
            .frame
            .clone()
            .expect("the woven body's return — the dispatch checked the weave");
        let ans_ty = match self.types.table().kind(f.frame_ty) {
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                .get(rut_ir::async_frame::ANSWER_FIELD as usize)
                .map(|fi| fi.ty)
                .unwrap_or(TY_NIL),
            _ => TY_NIL,
        };
        match value {
            Some(v) => {
                let t = self.compile_expr(v, Some(ans_ty))?;
                // the async block's infer pass (v20): the
                // found type is RECORDED (the call site
                // unifies it into the answer and re-weaves);
                // the final weave checks as usual
                if self.weave.infer {
                    self.weave.founds.push(t);
                } else if !self.widens_val(v, t, ans_ty) {
                    self.build.err(
                        sp,
                        format!(
                            "return type mismatch: `{}` expected, `{}` returned",
                            self.types.name(ans_ty),
                            self.types.name(t)
                        ),
                    );
                }
                let src = self.code.last_reg();
                let repr = self.types.table().repr_of(ans_ty);
                self.emit(
                    Op::SetF {
                        obj: f.frame_reg,
                        field: rut_ir::async_frame::ANSWER_FIELD,
                        val: src,
                        repr,
                    },
                    sp,
                );
            }
            None => {
                if self.types.table().is_ref(ans_ty) {
                    let null = self.emit_null(sp);
                    let repr = self.types.table().repr_of(ans_ty);
                    self.emit(
                        Op::SetF {
                            obj: f.frame_reg,
                            field: rut_ir::async_frame::ANSWER_FIELD,
                            val: null,
                            repr,
                        },
                        sp,
                    );
                }
            }
        }
        let null = self.emit_null(sp);
        self.emit(
            Op::SetF {
                obj: f.frame_reg,
                field: rut_ir::async_frame::STATE_FIELD,
                val: null,
                repr: Repr::Ref,
            },
            sp,
        );
        self.emit(Op::Ret { val: None }, sp);
        Ok(())
    }
}

/// Compile one async fn instantiation into the emit sink: the weave
/// sketched in the module docs. Dispatched from `FnCompiler::compile`
/// when the fn node is `is_async`.
///
/// v20 — the sugar law: `async fn work(params) -> T { BODY }` is sugar
/// over `fn work(params) -> Future<T> { return async { BODY }; }`. No
/// context is injected — the frame record IS the context; an async
/// fn's parameters are ordinary values.
pub(crate) fn compile_async_fn<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types<'a>,
    build: &mut Build<'a>,
    inst: &Inst,
    fid: u32,
) -> TcResult<()> {
    let FnKey::Free(ref name) = inst.key else {
        unreachable!("async dispatch only queues free fns")
    };
    let Some(node) = scope.fn_decl(name.id) else {
        return Ok(()); // unknown fn — already diagnosed
    };
    // the fn's label is the declared row's own spelling — the join
    // reads the fn's own file's text (the filed-node law; the file is
    // the explicit half)
    let m = node.file;
    let fname = scope.ir_name(m, node.get(scope.files()).name);
    let f = node.get(scope.files()).clone();
    let ret_ty = f
        .ret
        .map(|r| types.resolve_sig_ty_deep(build, scope, names, emit, m, r, &[], None))
        .unwrap_or(TY_NIL);
    // the fn's parameters become the frame's first cell fields; the
    // yield's argv carries only the frame — the call site writes the
    // params into the frame before it is ever driven. The trait-typed
    // parameters carry the Inst's origins positionally (the same law
    // the ordinary body compiler follows): the call site pinned the
    // concrete arguments, and the body's boxed passes re-bind through
    // them.
    let mut param_fields: Vec<(rut_ir::Name, TypeId)> = Vec::new();
    let mut param_origins: Vec<Vec<TypeId>> = Vec::new();
    let mut origin_iter = inst.iface_origins.iter();
    for p in &f.params {
        let ParamRef::Param(ph) = *p else {
            build.err(
                scope.at_any(m, p.any()),
                "parameter needs a type annotation",
            );
            return Err(());
        };
        let (name, t) = {
            let n = ph.get(scope.ast(m));
            (scope.ir_name(m, n.name), n.ty)
        };
        match t {
            Some(t) => {
                let ty = types.resolve_sig_ty_deep(build, scope, names, emit, m, t, &[], None);
                let origins = if matches!(types.table().kind(ty), TyKind::IfaceObj { .. }) {
                    origin_iter.next().cloned().into_iter().collect()
                } else {
                    Vec::new()
                };
                param_origins.push(origins);
                param_fields.push((name, ty));
            }
            None => {
                build.err(
                    scope.at_any(m, p.any()),
                    "parameter needs a type annotation",
                );
                return Err(());
            }
        }
    }
    let Some(body) = f.body else {
        return Err(()); // a bodiless signature never weaves — nothing to compile
    };
    let layout = ensure_layout(
        scope,
        types,
        fid,
        fname.clone(),
        ret_ty,
        param_fields.clone(),
    );
    weave_async_body_infer(
        scope,
        names,
        emit,
        node.file,
        types,
        build,
        fid,
        fname,
        layout,
        InFile::new(node.file, body),
        param_fields,
        param_origins,
        false,
    )
}

/// The shared weave: dispatch + arms + the body, one FuncCode per
/// async producer (an `async fn`'s body or an `async { }` block's).
/// `name` is the weaved fn's spelling (the fn's name, or the block's
/// reserved `#async@<node>`); the frame alone is the yield ABI.
#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
pub(super) fn weave_async_body_infer<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    m: ModuleId,
    types: &mut Types<'a>,
    build: &mut Build<'a>,
    fid: u32,
    name: rut_ir::Name,
    layout: Layout,
    body: InFile<Handle<BlockNode>>,
    param_fields: Vec<(rut_ir::Name, TypeId)>,
    param_origins: Vec<Vec<TypeId>>,
    infer: bool,
) -> TcResult<()> {
    let frame_local = rut_ir::Name::new(crate::pkg::state::intern(names, "#frame"), "#frame");
    let body_lo = body.span(scope.files());
    let ret_ty = match types.table().kind(layout.frame_ty) {
        // the frame is a record cell — Struct | AsyncFrame share the
        // read (the mint above guarantees the row is an AsyncFrame)
        TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
            .get(af::ANSWER_FIELD as usize)
            .map(|f| f.ty)
            .unwrap_or(TY_NIL),
        _ => TY_NIL,
    };

    let env = TyEnv::new(
        scope,
        names,
        emit,
        types,
        build,
        TyEnvIn {
            subst: Vec::new(),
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
        Weave::new(infer),
        body_lo.range(0, 0),
        m,
    );
    // the USER's return type — `return expr` in the body type-checks
    // against it and its value lands in the frame's answer field
    // (the FuncCode's own ret stays TY_NIL: the weaved fn is the
    // Future::yield thunk, its answer rides the frame, not the ABI)
    c.env.set_ret(ret_ty);
    // argv: reg 0 the frame (the FuncCode's only param — the driving
    // loop supplies it per drive)
    let frame_reg = c.new_reg(layout.frame_ty);
    let state_reg = c.new_reg(layout.ckpt_ty);
    c.fn_scope
        .bind(frame_local, frame_reg, layout.frame_ty, false, Vec::new());
    // the producer's values (an async fn's params; an async block's
    // captures): fields LOCALS_BASE.. — restore at every arm
    for (i, (pname, pty)) in param_fields.iter().enumerate() {
        let reg = c.new_reg(*pty);
        let field = af::LOCALS_BASE + i as u32;
        let origins = param_origins.get(i).cloned().unwrap_or_default();
        c.fn_scope.bind_on_frame(
            pname.clone(),
            reg,
            *pty,
            // params are mutable by default — no const params
            false,
            origins,
            field,
        );
    }
    c.weave.attach(WeaveFrame {
        reg: frame_reg,
        ty: layout.frame_ty,
        ckpt_ty: layout.ckpt_ty,
        first_field: af::LOCALS_BASE + param_fields.len() as u32,
    });

    // entry: the dispatch lives at the END (the arm labels exist by
    // then); pc0 jumps to it
    let l_dispatch = c.new_label();
    let l_retire = c.new_label();
    let l_s0 = c.new_label();
    c.jmp(l_dispatch);

    // s0 — the fresh start: the probe fires here too, so an abort that
    // lands before the first drive never runs the body
    c.bind(l_s0);
    let l_drop0 = c.new_label();
    let l_live0 = c.new_label();
    emit_cancelled_probe(&mut c, body_lo, l_drop0, l_live0);
    c.bind(l_live0);
    emit_restore(&mut c, body_lo, &[]);
    // the capture law's pre-pass: an async body's locals promote like
    // any frame's (the hidden cell rides the frame field)
    c.captures.pre_pass(
        c.pkg_scope,
        m,
        c.names,
        c.emit,
        c.types,
        c.build,
        c.env.subst(),
        ExprRef::Block(body.value),
    );
    if c.compile_block(body.value).is_err() {
        return Err(());
    }
    if let Some(base) = c
        .weave
        .place_spill_run(c.names, c.types, |r| c.code.ty_of(r))
    {
        c.code.resolve_slots(base);
    }
    // completion — the value is discarded (no handle can receive it in v1)
    emit_completion(&mut c, body_lo);
    // the s0 drop path — an abort that lands before the first drive (or
    // while parked at state s0) never runs the body
    c.bind(l_drop0);
    emit_drop_path(&mut c, body_lo, &[]);
    c.bind(l_retire);
    c.emit(Op::Ret { val: None }, body_lo.range(0, 0));

    // dispatch — the resume law: the state field names the arm
    c.bind(l_dispatch);
    c.emit(
        Op::GetF {
            dst: state_reg,
            obj: frame_reg,
            field: af::STATE_FIELD,
            repr: c.types.table().repr_of(layout.ckpt_ty),
        },
        body_lo.range(0, 0),
    );
    let mut table_labels = vec![l_s0];
    let arm_labels = c
        .weave
        .frame
        .as_ref()
        .map(|f| f.arm_labels.clone())
        .unwrap_or_default();
    table_labels.extend(arm_labels.iter().copied());
    c.br_table(state_reg, &table_labels, l_retire, body_lo.range(0, 0));
    // well-formedness: the fn ends in Ret — the dispatch
    // always jumps, this is the unreachable tail
    c.emit(Op::Ret { val: None }, body_lo.range(0, 0));

    patch_members(c.types, layout.ckpt_ty, table_labels.len() as u32);

    let founds = std::mem::take(&mut c.weave.founds);
    if c.weave.infer {
        c.types.mint_mut().record_block_founds(fid, founds);
    }
    let shape = FuncShape {
        name: name.text.to_string().into_boxed_str(),
        params: vec![layout.frame_ty],
        ret: TY_NIL,
        n_captures: 0,
    };
    c.finish(fid, shape);
    Ok(())
}

/// The cancelled probe at an arm: the frame's flag (read directly off
/// the frame record — the only reader) branches to the drop path or
/// the live continuation.
pub(super) fn emit_cancelled_probe(
    c: &mut FnCompiler,
    sp_lo: ModuleFileSpan,
    l_drop: u32,
    l_live: u32,
) {
    let frame_reg = c.weave.frame_reg();
    let flag = c.new_reg(TY_BOOL);
    c.emit(
        Op::GetF {
            dst: flag,
            obj: frame_reg,
            field: af::CANCELLED_FIELD,
            repr: c.types.table().repr_of(TY_BOOL),
        },
        sp_lo,
    );
    c.br(flag, l_drop, l_live);
}

/// Register `r`'s register-relative slot in the park-spill run.
fn park_slot(r: u16) -> u32 {
    r as u32 - 1
}

/// The positional staging set of a park whose entry top is `top`: every
/// register in `1..=top` but the frame cell and the mirrored bindings.
pub(super) fn park_staging(c: &FnCompiler, top: u16) -> Vec<u16> {
    let frame_reg = c.weave.frame_reg();
    let mirrored: Vec<u16> = c.fn_scope.frame_backed().map(|(reg, ..)| reg).collect();
    (1..=top)
        .filter(|&r| r != frame_reg && !mirrored.contains(&r))
        .collect()
}

/// Spill every staged register into the frame's park-spill run before the probe.
pub(super) fn emit_park_spill(c: &mut FnCompiler, staging: &[u16], sp_lo: ModuleFileSpan) {
    let frame_reg = c.weave.frame_reg();
    for &r in staging {
        let repr = c.types.table().repr_of(c.code.ty_of(r));
        c.emit_frame_slot(
            Op::SetF {
                obj: frame_reg,
                field: park_slot(r),
                val: r,
                repr,
            },
            sp_lo,
        );
    }
}

/// Restore every cell-backed local from the frame cell, then every
/// staged register from the park-spill run — no liveness analysis.
pub(super) fn emit_restore(c: &mut FnCompiler, sp_lo: ModuleFileSpan, staging: &[u16]) {
    let frame_reg = c.weave.frame_reg();
    let backs: Vec<(u16, u32, TypeId)> = c.fn_scope.frame_backed().collect();
    for (reg, field, ty) in backs {
        let repr = c.types.table().repr_of(ty);
        c.emit(
            Op::GetF {
                dst: reg,
                obj: frame_reg,
                field,
                repr,
            },
            sp_lo,
        );
    }
    for &r in staging {
        let repr = c.types.table().repr_of(c.code.ty_of(r));
        c.emit_frame_slot(
            Op::GetF {
                dst: r,
                obj: frame_reg,
                field: park_slot(r),
                repr,
            },
            sp_lo,
        );
    }
}

/// Completion: the ANSWER lane first (nil — a valueless completion; a
/// `return expr` stores the real value on its own path and retires the
/// same way), then the DONE sentinel (null) into the state field, then
/// a plain Ret — a well-formed exit the driving loop reads off the
/// state. The order is the awaiter contract: the answer must be in
/// place BEFORE the state retires, or the woken awaiter reads a null.
fn emit_completion(c: &mut FnCompiler, sp_lo: ModuleFileSpan) {
    let frame_reg = c.weave.frame_reg();
    let frame_ty = c.weave.frame.as_ref().map(|f| f.frame_ty);
    let ans_ty = frame_ty.and_then(|ty| match c.types.table().kind(ty) {
        TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
            fields.get(af::ANSWER_FIELD as usize).map(|f| f.ty)
        }
        _ => None,
    });
    if let Some(ans_ty) = ans_ty {
        if c.types.table().is_ref(ans_ty) {
            // ref answers are nulled explicitly; prim answers are born
            // zeroed by the NewCell (the zero word IS nil/0)
            let null = c.emit_null(sp_lo);
            c.emit(
                Op::SetF {
                    obj: frame_reg,
                    field: af::ANSWER_FIELD,
                    val: null,
                    repr: c.types.table().repr_of(ans_ty),
                },
                sp_lo,
            );
        }
    }
    let null = c.emit_null(sp_lo);
    c.emit(
        Op::SetF {
            obj: frame_reg,
            field: af::STATE_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    c.emit(Op::Ret { val: None }, sp_lo);
}

/// The drop path: retire the state first (a second abort answers
/// `false`), clear this frame's pending edge (the awaited frame's
/// awaiter slot must not keep a retired frame alive), then release
/// every ref-typed cell-backed local — `SetF null` drops the refcount;
/// the interpreter's disposal drain then runs `dispose` on the released
/// cells LIFO, in reverse declaration order — and a plain Ret.
pub(super) fn emit_drop_path(c: &mut FnCompiler, sp_lo: ModuleFileSpan, staging: &[u16]) {
    let frame_reg = c.weave.frame_reg();
    // Release the parked reference-typed slots first, youngest first (one null).
    let mut staged_null: Option<u16> = None;
    for &r in staging.iter().rev() {
        let repr = c.types.table().repr_of(c.code.ty_of(r));
        if !repr.is_ref() {
            continue;
        }
        let val = match staged_null {
            Some(n) => n,
            None => {
                let n = c.emit_null(sp_lo);
                staged_null = Some(n);
                n
            }
        };
        c.emit_frame_slot(
            Op::SetF {
                obj: frame_reg,
                field: park_slot(r),
                val,
                repr: Repr::Ref,
            },
            sp_lo,
        );
    }
    let null = c.emit_null(sp_lo);
    c.emit(
        Op::SetF {
            obj: frame_reg,
            field: af::STATE_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    // clear the pending edge, if one is set (the s0 drop path never parked);
    // opaque, never the frame type — the frame's own spill run must not recurse
    let pend = c.new_reg(TY_OPAQUE);
    c.emit(
        Op::GetF {
            dst: pend,
            obj: frame_reg,
            field: af::PENDING_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    let l_clr = c.new_label();
    let l_done = c.new_label();
    c.br(pend, l_clr, l_done);
    c.bind(l_clr);
    let null = c.emit_null(sp_lo);
    c.emit(
        Op::SetF {
            obj: pend,
            field: af::AWAITER_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    c.emit(
        Op::SetF {
            obj: frame_reg,
            field: af::PENDING_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    c.bind(l_done);
    // Release every ref-typed cell-backed local, in BINDING order: the
    // pending-drop drain runs LIFO, so the callbacks fire in reverse
    // declaration order (the later local's cleanup runs
    // first). `SetF null` drops the refcount; the frame cell's own
    // release later finds nulls.
    let backs: Vec<(u32, TypeId)> = c.fn_scope.frame_fields().collect();
    for (field, ty) in backs {
        if !c.types.table().is_ref(ty) {
            continue;
        }
        let null = c.emit_null(sp_lo);
        c.emit(
            Op::SetF {
                obj: frame_reg,
                field,
                val: null,
                repr: c.types.table().repr_of(ty),
            },
            sp_lo,
        );
    }
    c.emit(Op::Ret { val: None }, sp_lo);
}
