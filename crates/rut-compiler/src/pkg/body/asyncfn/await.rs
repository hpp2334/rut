//! The await expansion: the resume arm, the park, and the answer read over an engine-woven future.

use super::weave::{
    emit_cancelled_probe, emit_drop_path, emit_park_spill, emit_restore, park_staging,
};
use super::*;

/// The await expansion (`ExprKind::Await` inside an async body). The
/// operand must be an ENGINE-WOVEN future — the probe reads the
/// engine-reserved state field, so a user impl has nothing to read.
pub(crate) fn compile_await(
    c: &mut FnCompiler,
    expr: ExprRef,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    if !c.weave.is_woven() {
        c.ctx.err(sp, "`await` outside an async fn — async/await is the Future-only vocabulary; drive futures from an async body or through a launcher");
        return Err(());
    }
    let entry_top = c.code.highest_reg();
    let frame = AsyncFrameView {
        frame_reg: c.weave.frame_reg(),
    };
    let t = c.compile_expr(expr, None)?;
    // v20 await-legality: the operand's type is `Future<T>` — the ONE
    // surface spelling (an async fn call, an `async { }` block, `sleep`,
    // a select/completer mint). Plain type identity: every producer
    // mints the closed struct, so `await` never asks "which kind" — and
    // nothing else is awaitable (the walls: a user type cannot BE a
    // Future).
    let elem = match c.ctx.future_elem(t) {
        Some(elem) => elem,
        // the quiet-audit law: a poison operand already diagnosed at
        // its own failure — the awaitable verdict on `<err>` stays
        // silent
        None if c.ctx.ty_is_err(t) => return Err(()),
        None => {
            if c.ctx.types.type_at(t).name.id == sym::LAUNCHED_FUTURE_HANDLE {
                c.ctx.err(sp, "cannot `await` a LaunchedFutureHandle — the receipt is not a Future and cannot be re-launched");
            } else if matches!(c.ctx.types.kind(t), TyKind::AsyncFrame { .. }) {
                c.ctx.err(sp, format!(
                    "`await` needs a `Future<..>` — `{}` is a raw frame type and cannot surface anymore; the call's `Future<T>` is the awaitable",
                    c.ctx.type_name(t)
                ));
            } else {
                c.ctx.err(
                    sp,
                    format!(
                        "`await` needs a Future — `{}` is not one",
                        c.ctx.type_name(t)
                    ),
                );
            }
            return Err(());
        }
    };
    let fut = c.code.last_reg();
    let sp_lo = sp;
    // THE PARK SPILL (the total park-spill law): every register the body
    // has in flight — a temporary, a staged argument, loop control, a
    // binding without a field — is written to the frame's spill run BEFORE
    // the probe, exactly like the pending edge below: the probe may fall
    // straight through or park, and the resume arm restores from the run
    // either way
    let staging = park_staging(c, entry_top);
    if !staging.is_empty() {
        emit_park_spill(c, &staging, sp_lo);
        c.weave.note_park(entry_top);
    }
    // the core `Future<T>` struct is a Data cell; its private field `h`
    // is the erasure box over the engine frame. Generated code is core's
    // implementer: unwrap `h` (field 0 is the box's payload slot) and
    // type the result with the canonical frame view the await's field
    // ops and the yield dispatch read.
    let shell_ty = c.ctx.mk_future_frame(elem);
    let hbox = c.new_reg(TY_OPT_OPAQUE);
    c.emit(
        Op::GetF {
            dst: hbox,
            obj: fut,
            field: af::FUTURE_H_FIELD,
            repr: Repr::Ref,
        },
        sp,
    );
    let fr = c.new_reg(shell_ty);
    c.emit(
        Op::GetF {
            dst: fr,
            obj: hbox,
            field: 0,
            repr: Repr::Ref,
        },
        sp,
    );
    // the CallI aims at the `Future<elem>` struct's designated yield slot
    // (the struct layout binding — every engine frame over this elem
    // fills it; the vtable dispatches by the cell's own frame type)
    let fut_inst = c.ctx.mk_future_inst(sym::FUTURE, elem);
    let yield_slot = c
        .ctx
        .iface_slot(fut_inst, 0)
        .expect("a Future instantiation has exactly one member");
    let ckpt_ty = c.weave.ckpt_ty().expect("checked above");
    let l_sresume = c.new_label();
    let k = c.weave.reserve_arm(l_sresume).expect("checked above");
    // THE ANSWER: the awaited frame's element — the `Future<T>` struct's
    // T (the await expression's value, the rut-http
    // face's whole point: `let r = await http_send(..)`).
    let ans_ty = elem;
    let ans = c.new_reg(ans_ty);
    // spill the future into MY pending edge FIRST — the probe may fall
    // straight through (already-done future) or park, and the resume
    // arm recovers the edge (and reads the answer) through this field
    // either way
    c.emit(
        Op::SetF {
            obj: frame.frame_reg,
            field: af::PENDING_FIELD,
            val: fr,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    // probe: null state = already done → straight to the resume arm;
    // anything else (fresh or parked) → drive it one step
    let st = c.new_reg(TY_OPAQUE);
    c.emit(
        Op::GetF {
            dst: st,
            obj: fr,
            field: af::STATE_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    let l_drive = c.new_label();
    c.br(st, l_drive, l_sresume);
    c.bind(l_drive);
    {
        let (argv_off, argc) = c.pool_args(&[fr]);
        c.emit(
            Op::CallI {
                slot: yield_slot,
                argv_off,
                argc,
                dst: NOREG,
            },
            sp_lo,
        );
    }
    let st2 = c.new_reg(TY_OPAQUE);
    c.emit(
        Op::GetF {
            dst: st2,
            obj: fr,
            field: af::STATE_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    let l_park = c.new_label();
    c.br(st2, l_park, l_sresume);
    // park: register the awaiter edge (pending is already spilled),
    // record MY resume state, ret — the frame suspends; the driving
    // loop re-enqueues it when the awaited frame completes (or the
    // timer fires)
    c.bind(l_park);
    {
        let frame_reg = frame.frame_reg;
        c.emit(
            Op::SetF {
                obj: fr,
                field: af::AWAITER_FIELD,
                val: frame_reg,
                repr: Repr::Ref,
            },
            sp_lo,
        );
        let e = c.new_reg(ckpt_ty);
        c.emit(
            Op::EnumNew {
                dst: e,
                ty: ckpt_ty,
                member: k,
            },
            sp_lo,
        );
        c.emit(
            Op::SetF {
                obj: frame_reg,
                field: af::STATE_FIELD,
                val: e,
                repr: Repr::Ref,
            },
            sp_lo,
        );
        c.emit(Op::Ret { val: None }, sp_lo);
    }
    // the resume arm — the brtable lands here after the park, and the
    // ready paths fall in: the cancelled probe first, then the pending
    // edges clear, then the locals restore, then the ANSWER read, then
    // the continuation
    c.bind(l_sresume);
    let l_drop = c.new_label();
    let l_live = c.new_label();
    emit_cancelled_probe(c, sp_lo, l_drop, l_live);
    c.bind(l_live);
    let frame_reg = frame.frame_reg;
    // the spilled edge IS the awaited future (set before the probe);
    // clear both halves of the pair through it, and keep the register —
    // the answer read below goes through the same edge
    let fut2 = c.new_reg(shell_ty);
    c.emit(
        Op::GetF {
            dst: fut2,
            obj: frame_reg,
            field: af::PENDING_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    {
        let null = c.emit_null(sp_lo);
        c.emit(
            Op::SetF {
                obj: fut2,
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
    }
    emit_restore(c, sp_lo, &staging);
    // THE ANSWER READ: the completed frame stored its value in its
    // answer lane before retiring the state field — the resume arm
    // lifts it as the await expression's value
    c.emit(
        Op::GetF {
            dst: ans,
            obj: fut2,
            field: af::ANSWER_FIELD,
            repr: c.ctx.types.repr_of(ans_ty),
        },
        sp_lo,
    );
    // the continuation label: the arm jumps to the code right after the
    // await (which may sit inside a loop — the state machine re-enters
    // the loop body at its continuation)
    let l_cont = c.new_label();
    c.jmp(l_cont);
    c.bind(l_drop);
    emit_drop_path(c, sp_lo, &staging);
    c.bind(l_cont);
    // the await's value — set AFTER the drop path's spill (new_reg
    // drives last_reg, and the drop path's null constants must not
    // win); the consumer (a let, an arg, a return) reads it from here
    c.code.set_last_reg(ans);
    Ok(ans_ty)
}

struct AsyncFrameView {
    frame_reg: u16,
}
