//! The `async { }` block: its body is typechecked under a child frame on
//! the same compiler; the two-pass answer inference runs there, and the
//! final typed IR rides the `AsyncBlock` node (lowering mints the cold
//! future over the block's body).

use super::*;
use crate::keyed::NodeKey;
use crate::pkg::state::TypeComposing;

/// Which home is asking for the desugared async body: a spelled
/// `async { }` block or an `async` declaration's body. The missing-return
/// message and span answer to the declaration's own home (L16).
pub(crate) enum AsyncHome {
    Block,
    Decl {
        name: rut_ast::Name,
        ret_at: ModuleFileSpan,
    },
}

/// The `Future<T>` composition door for local instantiation lanes (L2):
/// `Future<T>` when the declaration is `async`, the plain answer
/// otherwise.
impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn future_ret(&mut self, is_async: bool, elem: TypeId) -> TypeId {
        if is_async {
            TypeComposing::future(elem).intern(&mut self.compile.types, &mut self.compile.names)
        } else {
            elem
        }
    }
}

/// The async block call site (`ExprKind::AsyncBlock`): captures by value
/// per the frame chain, the two-pass answer inference, and a value typed
/// `Future<T>` — the lowering emits the cold `MakeFuture`.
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
    let m = c.recorder.mark();
    let body = node.get(c.compile.scope.files()).body;
    let expected_elem = expected.and_then(|e| c.compile.types.future_elem(e));
    let node_key = c.compile.scope.node_key(node.file, node.value.any());
    let elem = match compile_async_body(
        c,
        InFile::new(node.file, body),
        node_key,
        expected_elem,
        AsyncHome::Block,
        sp,
    ) {
        Ok(t) => t,
        Err(e) => {
            c.recorder.abort(m);
            return Err(e);
        }
    };
    let child = c
        .recorder
        .take_async_child()
        .unwrap_or_else(|| unreachable!("async block typecheck notes its child"));
    let fut_ty = c.future_ret(true, elem);
    let kind = crate::typed::Kind::AsyncBlock { child };
    c.recorder.node(kind, c.compile.types.key_of(fut_ty), m, sp);
    Ok(fut_ty)
}

/// The shared async-body door: the declaration's desugared body and a
/// spelled `async { }` block both run here. Answers the element type
/// `T`; the child IR is noted via `note_async_child` under `node`.
pub(crate) fn compile_async_body(
    c: &mut FnCompiler,
    body: InFile<Handle<BlockNode>>,
    node: NodeKey,
    expected_elem: Option<TypeId>,
    home: AsyncHome,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let body_sp = body.span(c.compile.scope.files());
    let diags_before = c.compile.build.diags().len();
    let elem = match expected_elem {
        Some(e) => {
            let env = c.env.child(true, false);
            let save = c.enter_child(env, body_sp.range(0, 0), body.file);
            let outcome: TcResult<()> = (|| {
                c.env.set_ret(e);
                let tail_ty = c.compile_block_value(body.value, Some(e))?;
                if let Some(t) = tail_ty {
                    c.check_body_tail(body.value, t, e);
                }
                if !c.recorder.terminated() && e != TY_NIL && !c.compile.types.is_err(e) {
                    let (span, msg) = missing_return(c, &home, body_sp, e);
                    c.compile.build.err(span, msg);
                }
                Ok(())
            })();
            let recorder = c.leave_child(save);
            outcome?;
            let ir = c.finish_child_ir(recorder, e).ok_or(())?;
            note_child(c, node, ir);
            e
        }
        None => {
            // pass 1: infer the returns' found types
            let env = c.env.child(true, true);
            let save = c.enter_child(env, body_sp.range(0, 0), body.file);
            let outcome: TcResult<()> = (|| {
                c.env.set_ret(TY_NIL);
                let tail_ty = c.compile_block_value(body.value, None)?;
                if let Some(t) = tail_ty {
                    c.env.note_block_founded(t);
                }
                Ok(())
            })();
            let founds = c.env.take_block_founds();
            let _ = c.leave_child(save);
            outcome?;
            if c.compile.build.diags().len() > diags_before {
                return Err(());
            }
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
                if !c.compile.types.is_err(a) && !c.compile.types.is_err(b) {
                    let (err_sp, msg) = returns_disagree(c, &home, a, b, sp);
                    c.compile.build.err(err_sp, msg);
                    return Err(());
                }
            }
            let elem = first.unwrap_or(TY_NIL);
            // pass 2: the found answer re-checks with the answer armed
            let env = c.env.child(true, false);
            let save = c.enter_child(env, body_sp.range(0, 0), body.file);
            let outcome: TcResult<()> = (|| {
                c.env.set_ret(elem);
                let tail_ty = c.compile_block_value(body.value, Some(elem))?;
                if let Some(t) = tail_ty {
                    c.check_body_tail(body.value, t, elem);
                }
                if !c.recorder.terminated() && elem != TY_NIL && !c.compile.types.is_err(elem) {
                    let (span, msg) = missing_return(c, &home, body_sp, elem);
                    c.compile.build.err(span, msg);
                }
                Ok(())
            })();
            let recorder = c.leave_child(save);
            outcome?;
            if c.compile.build.diags().len() > diags_before {
                return Err(());
            }
            let ir = c.finish_child_ir(recorder, elem).ok_or(())?;
            note_child(c, node, ir);
            elem
        }
    };
    Ok(elem)
}

fn missing_return(
    c: &mut FnCompiler,
    home: &AsyncHome,
    body_sp: ModuleFileSpan,
    elem: TypeId,
) -> (ModuleFileSpan, String) {
    match home {
        AsyncHome::Block => (
            body_sp,
            format!(
                "missing return: the `async {{ }}` block is `-> {}` but a path reaches the end of the body",
                c.ty_name(elem)
            ),
        ),
        AsyncHome::Decl { name, ret_at } => (
            *ret_at,
            format!(
                "missing return: `{}` is `-> {}` but a path reaches the end of the body",
                c.spelling(*name),
                c.ty_name(elem)
            ),
        ),
    }
}

fn returns_disagree(
    c: &mut FnCompiler,
    home: &AsyncHome,
    a: TypeId,
    b: TypeId,
    sp: ModuleFileSpan,
) -> (ModuleFileSpan, String) {
    match home {
        AsyncHome::Block => (
            sp,
            format!(
                "an async block's returns disagree — `{}` and `{}` (the answer is ONE type; annotate the binding to pin it)",
                c.ty_name(a),
                c.ty_name(b)
            ),
        ),
        AsyncHome::Decl { name, ret_at } => (
            *ret_at,
            format!(
                "`{}`'s returns disagree — `{}` and `{}` (the answer is ONE type; annotate the binding to pin it)",
                c.spelling(*name),
                c.ty_name(a),
                c.ty_name(b)
            ),
        ),
    }
}

fn note_child(c: &mut FnCompiler, node: NodeKey, ir: crate::typed::TypedIr) {
    c.recorder.note_async_child(crate::typed::ChildIr {
        node,
        ir: Box::new(ir),
    });
}
