//! The await op (`ExprKind::Await`): ONE `Op::Await` — the engine
//! parks the running task's call stack at it, and the answer lands in
//! the destination register (the parked-stack law).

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
    if !c.env.in_async_body() {
        c.build.err(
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
    let elem = match c.types.future_elem(t) {
        Some(elem) => elem,
        // the quiet-audit law: a poison operand already diagnosed at
        // its own failure — the awaitable verdict on `<err>` stays
        // silent
        None if c.types.is_err(t) => return Err(()),
        None => {
            if c.types.table().type_at(t).name.id == sym::LAUNCHED_FUTURE_HANDLE {
                c.build.err(sp, "cannot `await` a LaunchedFutureHandle — the receipt is not a Future and cannot be re-launched");
            } else {
                c.build.err(
                    sp,
                    format!("`await` needs a Future — `{}` is not one", c.types.name(t)),
                );
            }
            return Err(());
        }
    };
    let fut = c.code.last_reg();
    let ans = c.new_reg(elem);
    c.emit(Op::Await { fut, dst: ans }, sp);
    // the await's value — the consumer (a let, an arg, a return) reads
    // it from here
    c.code.set_last_reg(ans);
    Ok(elem)
}
