//! The await expression (`ExprKind::Await`) typed IR: the operand is
//! `Future<T>` and the value is `T`; lowering emits `Await` over
//! the future cell (the parked-stack law).

use super::*;

/// The await expression. The operand's type is `Future<T>` — the ONE
/// surface spelling — and the expression's value is the element `T`.
/// Legal only inside an async body (`TyEnv::in_async_body` — an async
/// fn or method, an `async { }` block); elsewhere it diagnoses.
pub(crate) fn compile_await(
    c: &mut FnCompiler,
    expr: ExprRef,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let m = c.recorder.mark();
    let ty = match compile_await_inner(c, expr, sp) {
        Ok(t) => t,
        Err(e) => {
            c.recorder.abort(m);
            return Err(e);
        }
    };
    let ch = c.recorder.peek_children(m);
    let kind = crate::typed::Kind::Await {
        operand: ch[0],
        elem: c.compile.types.key_of(ty),
    };
    c.recorder.node(kind, c.compile.types.key_of(ty), m, sp);
    Ok(ty)
}

fn compile_await_inner(c: &mut FnCompiler, expr: ExprRef, sp: ModuleFileSpan) -> TcResult<TypeId> {
    if !c.env.in_async_body() {
        c.compile.build.err(
            sp,
            "`await` outside an async function — async/await is the Future-only vocabulary",
        );
        return Err(());
    }
    let t = c.compile_expr(expr, None)?;
    // v20 await-legality: the operand's type is `Future<T>`. Plain kind
    // identity: the row is composed structurally, so `await` asks the
    // kind once — and nothing else is awaitable (the walls: a user type
    // cannot BE a Future).
    let elem = match c.compile.types.future_elem(t) {
        Some(elem) => elem,
        // the quiet-audit law: a poison operand already diagnosed at
        // its own failure — the awaitable verdict on `<err>` stays
        // silent
        None if c.compile.types.is_err(t) => return Err(()),
        None => {
            if c.compile.types.table().type_at(t).name.id == sym::LAUNCHED_FUTURE_HANDLE {
                c.compile.build.err(sp, "cannot `await` a LaunchedFutureHandle — the receipt is not a Future and cannot be re-launched");
            } else {
                c.compile.build.err(
                    sp,
                    format!("`await` needs a Future — `{}` is not one", c.ty_name(t)),
                );
            }
            return Err(());
        }
    };
    let _ = sp;
    Ok(elem)
}
